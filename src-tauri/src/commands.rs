//! Tauri IPC commands for the app shell, settings and models. Image jobs are in `image_cmds.rs`.

use crate::hardware::Hardware;
use crate::recommend::{self, ModelView};
use crate::settings::Settings;
use crate::state::{AppState, EngineStatus};
use serde::Serialize;
use std::path::Path;
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ------------------------------------------------------------------ app / settings

#[derive(Serialize)]
pub struct AppInfo {
    version: String,
    root: String,
    data_dir: String,
    uploads_dir: String,
    images_dir: String,
    hardware: Hardware,
    settings: Settings,
    budget_mb: u64,
}

#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    let mut hw = state.hw.clone();
    hw.refresh_available();
    let settings = state.settings();
    AppInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        root: state.paths.root.to_string_lossy().into(),
        data_dir: state.paths.data.to_string_lossy().into(),
        uploads_dir: state.paths.uploads.to_string_lossy().into(),
        images_dir: state.paths.images.to_string_lossy().into(),
        budget_mb: recommend::budget_mb(&hw, settings.force_cpu),
        hardware: hw,
        settings,
    }
}

#[tauri::command]
pub async fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> CmdResult<Settings> {
    let before = state.settings();
    let saved = state.update_settings(|s| *s = settings).map_err(err)?;
    // GPU on/off changed: stop the engine so the next job restarts it on the right device.
    // Never kill a picture that is being made: wait until it finishes.
    if before.force_cpu != saved.force_cpu {
        tauri::async_runtime::spawn(async move {
            use tauri::Manager;
            let st = app.state::<AppState>();
            wait_until_idle(&st.image_cancel).await;
            st.stop_image(&app).await;
        });
    }
    Ok(saved)
}

/// Wait while a job that registered `slot`'s cancel token is still running.
async fn wait_until_idle(slot: &std::sync::Mutex<Option<CancellationToken>>) {
    while slot.lock().map(|g| g.is_some()).unwrap_or(false) {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

#[tauri::command]
pub fn engine_status(state: State<'_, AppState>) -> EngineStatus {
    state.status()
}

// ------------------------------------------------------------------ models

#[derive(Serialize)]
pub struct ModelsResponse {
    models: Vec<ModelView>,
    /// Model used for edits / for new pictures (the user's choice if it can do that, else the recommendation).
    active_edit: Option<String>,
    active_create: Option<String>,
}

#[tauri::command]
pub fn list_models(state: State<'_, AppState>) -> ModelsResponse {
    ModelsResponse { models: state.views(), active_edit: state.active_id("edit"), active_create: state.active_id("create") }
}

#[tauri::command]
pub fn rescan_models(state: State<'_, AppState>) -> ModelsResponse {
    state.rescan();
    list_models(state)
}

#[tauri::command]
pub fn set_active_model(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let entry = state.entry(&id).ok_or("Unknown model")?;
    if !entry.installed {
        return Err(format!("{} is not installed on this drive.", entry.name));
    }
    state.update_settings(|s| s.active_image = Some(id.clone())).map_err(err)?;
    Ok(())
}

// ------------------------------------------------------------------ misc

#[derive(Serialize)]
pub struct LicenseFile {
    name: String,
    content: String,
}

#[tauri::command]
pub fn read_licenses(state: State<'_, AppState>) -> Vec<LicenseFile> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<LicenseFile>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, base, out);
            } else if let Ok(s) = std::fs::read_to_string(&p) {
                let name = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                out.push(LicenseFile { name, content: s.chars().take(200_000).collect() });
            }
        }
    }
    let mut out = Vec::new();
    walk(&state.paths.licenses, &state.paths.licenses, &mut out);
    out
}

#[tauri::command]
pub fn open_folder(state: State<'_, AppState>, which: String) -> CmdResult<()> {
    let p = match which.as_str() {
        "models" => state.paths.models.clone(),
        "logs" => state.paths.logs.clone(),
        "images" => state.paths.images.clone(),
        _ => state.paths.data.clone(),
    };
    std::process::Command::new("explorer").arg(p).spawn().map_err(err)?;
    Ok(())
}
