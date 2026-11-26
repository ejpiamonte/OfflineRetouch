//! Application state: settings, model catalog, history and the one image engine.

use crate::applog;
use crate::engines::sd::SdEngine;
use crate::engines::Backend;
use crate::hardware::Hardware;
use crate::paths::Paths;
use crate::recommend::{self, ModelView};
use crate::registry::{self, ModelEntry};
use crate::settings::Settings;
use crate::store::Store;
use serde::Serialize;
use std::sync::{Mutex, RwLock};
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Default)]
pub struct EngineInfo {
    /// stopped | starting | ready | error
    pub state: String,
    pub model_id: Option<String>,
    pub backend: Option<Backend>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct EngineStatus {
    pub image: EngineInfo,
}

#[derive(Default)]
pub struct Engines {
    pub image: Option<SdEngine>,
}

pub struct AppState {
    pub paths: Paths,
    pub hw: Hardware,
    pub http: reqwest::Client,
    pub store: Store,
    pub settings: Mutex<Settings>,
    pub catalog: RwLock<Vec<ModelEntry>>,
    pub engines: tokio::sync::Mutex<Engines>,
    pub status: Mutex<EngineStatus>,
    pub image_cancel: Mutex<Option<CancellationToken>>,
    /// Models that failed on the GPU this session; they run on the CPU instead.
    pub gpu_failed: Mutex<std::collections::HashSet<String>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AppState {
    pub fn new(paths: Paths, hw: Hardware) -> anyhow::Result<AppState> {
        let store = Store::open(&paths.data.join("history.db"))?;
        let settings = Settings::load(&paths.data.join("settings.json"));
        let catalog = registry::scan(&paths.models);
        applog!(
            "startup root={} ram={}MB tier={:?} gpus={:?} models={}",
            paths.root.display(),
            hw.ram_total_mb,
            hw.tier,
            hw.gpus.iter().map(|g| format!("{} {}MB", g.name, g.vram_mb)).collect::<Vec<_>>(),
            catalog.iter().filter(|m| m.installed).count()
        );
        let mut st = EngineStatus::default();
        st.image.state = "stopped".into();
        Ok(AppState {
            http: reqwest::Client::builder().no_proxy().build()?,
            paths,
            hw,
            store,
            settings: Mutex::new(settings),
            catalog: RwLock::new(catalog),
            engines: tokio::sync::Mutex::new(Engines::default()),
            status: Mutex::new(st),
            image_cancel: Mutex::new(None),
            gpu_failed: Mutex::new(Default::default()),
        })
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> anyhow::Result<Settings> {
        let mut s = lock(&self.settings);
        f(&mut s);
        s.save(&self.paths.data.join("settings.json"))?;
        Ok(s.clone())
    }

    pub fn rescan(&self) {
        *self.catalog.write().unwrap_or_else(|e| e.into_inner()) = registry::scan(&self.paths.models);
    }

    pub fn views(&self) -> Vec<ModelView> {
        let force_cpu = self.settings().force_cpu;
        let cat = self.catalog.read().unwrap_or_else(|e| e.into_inner());
        recommend::assess(&self.hw, force_cpu, &cat)
    }

    pub fn entry(&self, id: &str) -> Option<ModelEntry> {
        self.catalog.read().unwrap_or_else(|e| e.into_inner()).iter().find(|m| m.id == id).cloned()
    }

    /// The model to use for `task` ("edit" or "create"): the user's choice if it can do that, else the recommendation.
    pub fn active_id(&self, task: &str) -> Option<String> {
        recommend::pick_active(&self.views(), task, self.settings().active_image.as_deref())
    }

    pub fn status(&self) -> EngineStatus {
        lock(&self.status).clone()
    }

    fn set_status(&self, app: &AppHandle, f: impl FnOnce(&mut EngineStatus)) {
        let snapshot = {
            let mut s = lock(&self.status);
            f(&mut s);
            s.clone()
        };
        let _ = app.emit("engine-status", snapshot);
    }

    fn image_gpu(&self, entry: &ModelEntry) -> (bool, bool) {
        let blocked = lock(&self.gpu_failed).contains(&entry.id);
        let g = if self.settings().force_cpu || blocked { None } else { self.hw.image_gpu(entry.size_mb) };
        (g.is_some(), g.map(|g| g.vendor == "NVIDIA").unwrap_or(false))
    }

    /// A job failed on the GPU: use the CPU for this model from now on (this session).
    pub async fn fall_back_to_cpu(&self, app: &AppHandle, id: &str) {
        lock(&self.gpu_failed).insert(id.to_string());
        if let Some(i) = self.engines.lock().await.image.take() {
            i.stop().await;
        }
        applog!("image model {id} failed on GPU; retrying on CPU");
        self.set_status(app, |s| s.image = EngineInfo { state: "stopped".into(), message: Some("Retrying on CPU…".into()), ..Default::default() });
    }

    /// Make sure the image engine runs `id`.
    pub async fn ensure_image(&self, app: &AppHandle, id: &str) -> anyhow::Result<(u16, Vec<String>)> {
        let entry = self.entry(id).ok_or_else(|| anyhow::anyhow!("Image model '{id}' not found"))?;
        anyhow::ensure!(entry.installed, "Image model '{}' is not installed on this drive.", entry.name);
        let mut eng = self.engines.lock().await;

        if let Some(i) = eng.image.as_mut() {
            // alive() only sees a dead process; responsive() also catches a hung sd-server.
            if i.model_id == id && i.alive() && crate::engines::sd::responsive(&self.http, i.port).await {
                return Ok((i.port, i.preview_modes.clone()));
            }
        }
        if let Some(old) = eng.image.take() {
            old.stop().await;
        }
        // On 8 GB PCs let sd-server drop its weights after 5 idle minutes, so the rest of the PC gets its RAM back.
        let ttl = if self.hw.tier == crate::hardware::Tier::Low { 300 } else { -1 };
        self.set_status(app, |s| {
            s.image = EngineInfo { state: "starting".into(), model_id: Some(id.to_string()), backend: None, message: Some(format!("Starting {}…", entry.name)) }
        });
        let (img_gpu, img_nvidia) = self.image_gpu(&entry);
        match SdEngine::start(&self.paths, &self.http, &entry, img_gpu, img_nvidia, ttl).await {
            Ok(e) => {
                let out = (e.port, e.preview_modes.clone());
                let backend = e.backend;
                eng.image = Some(e);
                self.set_status(app, |s| {
                    s.image = EngineInfo { state: "ready".into(), model_id: Some(id.to_string()), backend: Some(backend), message: None }
                });
                Ok(out)
            }
            Err(err) => {
                self.set_status(app, |s| {
                    s.image = EngineInfo { state: "error".into(), model_id: Some(id.to_string()), backend: None, message: Some(err.to_string()) }
                });
                Err(err)
            }
        }
    }

    /// Stop the image engine (e.g. after "Use CPU only" changed) so the next request restarts it.
    pub async fn stop_image(&self, app: &AppHandle) {
        if let Some(i) = self.engines.lock().await.image.take() {
            i.stop().await;
        }
        self.set_status(app, |s| s.image = EngineInfo { state: "stopped".into(), ..Default::default() });
    }

    pub async fn shutdown(&self) {
        if let Some(t) = lock(&self.image_cancel).take() {
            t.cancel();
        }
        if let Ok(mut eng) = self.engines.try_lock() {
            if let Some(i) = eng.image.take() {
                i.stop().await;
            }
        }
        self.store.checkpoint();
        applog!("shutdown complete");
    }

    pub fn set_image_cancel(&self, t: Option<CancellationToken>) {
        *lock(&self.image_cancel) = t;
    }
    pub fn cancel_image(&self) {
        if let Some(t) = lock(&self.image_cancel).as_ref() {
            t.cancel();
        }
    }
}
