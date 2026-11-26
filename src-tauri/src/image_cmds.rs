//! Image job IPC commands: edit a picture (instruction edit or retouch) or create a new one.

use crate::applog;
use crate::engines::{backend_order, sd, Backend};
use crate::registry;
use crate::state::AppState;
use crate::store::ImageRecord;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// After asking sd-server to cancel, wait this long for it to stop at a checkpoint. sd.cpp only checks
/// between denoising steps, and one step can take minutes (FLUX on a CPU), so after the grace period the
/// engine is killed instead. It restarts in about a second on the next request (weights load lazily).
const CANCEL_GRACE: Duration = Duration::from_secs(4);

// ------------------------------------------------------------------ images

#[derive(Deserialize)]
pub struct ImageRequest {
    model_id: Option<String>,
    prompt: String,
    negative: Option<String>,
    width: u32,
    height: u32,
    steps: u32,
    cfg: f32,
    seed: i64,
    /// "edit" (needs `source`) or "create" (default).
    #[serde(default)]
    mode: Option<String>,
    /// Picture to edit, as a data URL, already scaled by the UI to `width` x `height`.
    #[serde(default)]
    source: Option<String>,
    /// Retouch models only: PNG data URL, same size; white = repaint, black = keep.
    #[serde(default)]
    mask: Option<String>,
    /// Retouch models only: how far to move away from the source (0.05 to 1).
    #[serde(default)]
    strength: Option<f32>,
}

impl ImageRequest {
    fn is_edit(&self) -> bool {
        self.mode.as_deref() == Some("edit")
    }
}

/// How a request uses the model. Instruction editors (`edit`) take the picture as a reference image;
/// retouch models (`retouch`) start from it (img2img) and can be limited to a painted mask (inpaint).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Create,
    Instruct,
    Retouch,
}

fn usage(entry: &registry::ModelEntry, req: &ImageRequest) -> anyhow::Result<Use> {
    if !req.is_edit() {
        anyhow::ensure!(entry.has("txt2img"), "{} can only edit pictures. Choose another model to create new ones.", entry.name);
        return Ok(Use::Create);
    }
    anyhow::ensure!(req.source.is_some(), "Add a picture to edit first.");
    if entry.has("edit") {
        Ok(Use::Instruct)
    } else if entry.has("retouch") {
        Ok(Use::Retouch)
    } else {
        anyhow::bail!("{} can't edit pictures. Choose another model.", entry.name)
    }
}

/// Bytes of a `data:image/...;base64,` URL (size-checked) and the file extension to store it under.
fn decode_data_url(data_url: &str) -> anyhow::Result<(Vec<u8>, &'static str)> {
    let (meta, data) = data_url.split_once(',').ok_or_else(|| anyhow::anyhow!("bad image data"))?;
    anyhow::ensure!(meta.starts_with("data:image/") && meta.ends_with(";base64"), "bad image data");
    let ext = if meta.contains("image/jpeg") { "jpg" } else if meta.contains("image/webp") { "webp" } else { "png" };
    let bytes = B64.decode(data.trim())?;
    anyhow::ensure!(bytes.len() < 25 * 1024 * 1024, "The picture is larger than 25 MB.");
    Ok((bytes, ext))
}

/// Keep the edited picture in data/uploads so the history can show before/after. Named by content
/// (FNV-1a 64), so editing the same picture again doesn't store another copy.
fn save_source(dir: &std::path::Path, data_url: &str) -> anyhow::Result<String> {
    let (bytes, ext) = decode_data_url(data_url)?;
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    let name = format!("src-{hash:016x}.{ext}");
    let path = dir.join(&name);
    if !path.is_file() {
        std::fs::write(path, bytes)?;
    }
    Ok(name)
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ImageEvent {
    Status { message: String },
    /// Engine is ready and the job was submitted. Sent once per attempt (again after a GPU→CPU retry).
    Started { backend: Backend, on_gpu: bool, seconds_estimate: Option<u64> },
    Progress { stage: String, completed: Option<u64>, total: Option<u64>, elapsed_ms: u64, preview: Option<String> },
    Done { image: ImageRecord },
    /// `message` is short and user-facing ("Cancelled" exactly when the user cancelled). Raw text is in app.log.
    Error { message: String },
}

#[tauri::command]
pub async fn generate_image(app: AppHandle, state: State<'_, AppState>, req: ImageRequest, on_event: Channel<ImageEvent>) -> CmdResult<()> {
    let task = if req.is_edit() { "edit" } else { "create" };
    let id = req.model_id.clone().or_else(|| state.active_id(task)).ok_or("No image model is installed on this drive.")?;
    let entry = state.entry(&id).ok_or("Unknown image model")?;
    let _ = state.update_settings(|s| s.active_image = Some(id.clone()));
    let cancel = CancellationToken::new();
    state.set_image_cancel(Some(cancel.clone()));
    let mut used: Option<Backend> = None;
    let mut res = generate_inner(&app, &state, &entry, &req, &on_event, &cancel, &mut used).await;
    // GPU out of memory, driver trouble or a crashed engine: retry once on the CPU (slower, but it works).
    // Other failures (bad parameters, rejected request, ordinary job failure, the system-RAM guard)
    // don't demote the model.
    if let Err(e) = &res {
        let raw = format!("{e:#}");
        if !cancel.is_cancelled() && used.is_some_and(|b| b != Backend::Cpu) && sd::gpu_may_be_cause(&raw) {
            applog!("image error on GPU (will retry on CPU): {raw}");
            let _ = on_event.send(ImageEvent::Status { message: "Graphics card couldn't handle this model. Retrying on the processor (slower)…".into() });
            state.fall_back_to_cpu(&app, &entry.id).await;
            res = generate_inner(&app, &state, &entry, &req, &on_event, &cancel, &mut used).await;
        }
    }
    state.set_image_cancel(None);
    if let Err(e) = res {
        let message = if cancel.is_cancelled() { "Cancelled".to_string() } else { sd::friendly_error(&format!("{e:#}")) };
        applog!("image error: {e:#} -> shown as: {message}");
        let _ = on_event.send(ImageEvent::Error { message });
    }
    Ok(())
}

async fn generate_inner(
    app: &AppHandle,
    state: &AppState,
    entry: &registry::ModelEntry,
    req: &ImageRequest,
    ch: &Channel<ImageEvent>,
    cancel: &CancellationToken,
    used: &mut Option<Backend>,
) -> anyhow::Result<()> {
    *used = None;
    // Checked before the engine starts: a wrong model/task combination fails at once.
    let how = usage(entry, req)?;
    let st = state.status();
    if st.image.state != "ready" || st.image.model_id.as_deref() != Some(entry.id.as_str()) {
        let _ = ch.send(ImageEvent::Status { message: format!("Starting {}…", entry.name) });
    }
    // Starting can take minutes per backend (slow USB drive): let Cancel interrupt it.
    let (port, preview_modes) = tokio::select! {
        r = state.ensure_image(app, &entry.id) => r?,
        _ = cancel.cancelled() => {
            // Dropping the start future killed the half-started sd-server (kill_on_drop) and released the
            // engine lock; make sure the status doesn't stay on "starting". If another call owns the lock
            // (it is loading something else), leave it alone.
            let we_were_loading = state.engines.try_lock().map(|e| e.image.is_none()).unwrap_or(false);
            if we_were_loading {
                state.stop_image(app).await;
            }
            anyhow::bail!("Cancelled");
        }
    };
    anyhow::ensure!(!cancel.is_cancelled(), "Cancelled");
    let backend = state.status().image.backend.unwrap_or(Backend::Cpu);
    *used = Some(backend);

    let defaults = entry.defaults.clone().unwrap_or(Value::Null);
    let seed = if req.seed < 0 { (uuid::Uuid::new_v4().as_u128() & 0x7fff_ffff) as i64 } else { req.seed };
    let sampler = defaults.get("sampler").and_then(|s| s.as_str()).unwrap_or("euler");
    let mut sample_params = json!({
        "sample_method": sampler,
        "sample_steps": req.steps,
        "guidance": { "txt_cfg": req.cfg }
    });
    if let Some(s) = defaults.get("scheduler").and_then(|s| s.as_str()) {
        sample_params["scheduler"] = json!(s);
    }
    if let Some(f) = defaults.get("flow_shift").and_then(|f| f.as_f64()) {
        sample_params["flow_shift"] = json!(f);
    }
    // A one-step model (SDXS) would only decode the same image twice.
    let preview = if req.steps <= 1 { "none" } else { sd::preview_mode(&preview_modes) };
    let speed = speed_for(state, entry, backend, how == Use::Instruct);
    // A `tae` preview costs one tiny-decoder pass: ~0.3 s on a GPU, ~4 s on a CPU for SD1.5 512²
    // (measured +16% on a 90 s job). Where steps are that short, preview every other step; slow steps
    // (FLUX on a CPU: minutes each) get a preview every step.
    let step_s = speed.map(|s| s.step_s_mp * req.width as f64 * req.height as f64 / 1e6).unwrap_or(f64::MAX);
    let preview_interval = if preview == "tae" && backend == Backend::Cpu && req.steps > 2 && step_s < 60.0 { 2 } else { 1 };
    let mut body = json!({
        "prompt": req.prompt,
        "negative_prompt": req.negative.clone().unwrap_or_default(),
        "width": req.width,
        "height": req.height,
        "seed": seed,
        "batch_count": 1,
        "sample_params": sample_params,
        "lora": defaults.get("lora").cloned().unwrap_or(json!([])),
        "preview": preview,
        "preview_interval": preview_interval,
        "output_format": "png",
        "embed_image_metadata": true
    });
    match how {
        Use::Create => {}
        Use::Instruct => body["ref_images"] = json!([req.source]),
        Use::Retouch => {
            body["init_image"] = json!(req.source);
            body["strength"] = json!(req.strength.unwrap_or(0.6).clamp(0.05, 1.0));
            if let Some(m) = &req.mask {
                body["mask_image"] = json!(m);
            }
        }
    }
    // Saved before the job runs, so a failure here doesn't waste minutes of work.
    let source_file = match (&how, &req.source) {
        (Use::Create, _) | (_, None) => None,
        (_, Some(src)) => Some(save_source(&state.paths.uploads, src)?),
    };
    let submitted = Instant::now();
    let job_id = sd::submit(&state.http, port, &body).await?;
    let _ = ch.send(ImageEvent::Started {
        backend,
        on_gpu: backend != Backend::Cpu,
        seconds_estimate: speed.map(|s| s.seconds(req.width, req.height, req.steps)),
    });

    let mut cancel_sent: Option<Instant> = None;
    let mut poll_failures = 0u32;
    let mut last_preview_step: Option<u64> = None;
    let (mut sampling_from, mut sampling_to): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        tokio::time::sleep(Duration::from_millis(450)).await;
        if cancel.is_cancelled() {
            match cancel_sent {
                None => {
                    sd::cancel(&state.http, port, &job_id).await;
                    cancel_sent = Some(Instant::now());
                }
                Some(t) if t.elapsed() > CANCEL_GRACE => {
                    applog!("image cancel not honoured within {}s; stopping sd-server", CANCEL_GRACE.as_secs());
                    stop_engine_on(app, state, port).await;
                    anyhow::bail!("Cancelled");
                }
                Some(_) => {}
            }
        }
        let job = match sd::job(&state.http, port, &job_id).await {
            Ok(j) => j,
            Err(e) => {
                // A blip (the server still answers): keep polling. Otherwise it crashed or hangs: stop it so
                // the next request starts a fresh one.
                if poll_failures < 5 && sd::responsive(&state.http, port).await {
                    poll_failures += 1;
                    applog!("image job poll failed, retrying: {e:#}");
                    continue;
                }
                stop_engine_on(app, state, port).await;
                anyhow::bail!("image engine stopped unexpectedly: {e:#}");
            }
        };
        match job.get("status").and_then(|s| s.as_str()).unwrap_or("") {
            "completed" => {
                let b64 = job
                    .pointer("/result/images/0/b64_json")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow::anyhow!("The image engine returned no image"))?;
                let total_s = submitted.elapsed().as_secs_f64();
                let sampling_s = sampling_from.map(|a| sampling_to.unwrap_or_else(Instant::now).duration_since(a).as_secs_f64());
                record_speed(state, entry, backend, req, how == Use::Instruct, total_s, sampling_s);
                let file = format!("{}.png", uuid::Uuid::new_v4().simple());
                std::fs::write(state.paths.images.join(&file), B64.decode(b64)?)?;
                let params = json!({
                    "width": req.width, "height": req.height, "steps": req.steps, "cfg": req.cfg, "seed": seed,
                    "sampler": sampler, "model_name": entry.name, "backend": backend,
                    "seconds": (total_s * 10.0).round() / 10.0,
                });
                let mut params = params;
                if how != Use::Create {
                    params["mode"] = json!(if how == Use::Instruct { "edit" } else { "retouch" });
                    params["source"] = json!(source_file);
                    if how == Use::Retouch {
                        params["strength"] = body["strength"].clone();
                        params["masked"] = json!(req.mask.is_some());
                    }
                }
                let rec = state.store.add_image(&file, &req.prompt, req.negative.as_deref(), &entry.id, &params)?;
                state.store.checkpoint();
                let _ = ch.send(ImageEvent::Done { image: rec });
                return Ok(());
            }
            "failed" => anyhow::bail!("{}", sd::job_error(&job)),
            "cancelled" => anyhow::bail!("Cancelled"),
            _ => {
                let p = job.get("progress").cloned().unwrap_or(Value::Null);
                let stage = p.get("stage").and_then(|s| s.as_str()).unwrap_or("queued").to_string();
                if stage == "sampling" {
                    sampling_from.get_or_insert_with(Instant::now);
                } else if sampling_from.is_some() && sampling_to.is_none() {
                    sampling_to = Some(Instant::now());
                }
                let step = job.pointer("/preview/step").and_then(|s| s.as_u64());
                let preview = if step.is_some() && step != last_preview_step {
                    last_preview_step = step;
                    job.pointer("/preview/b64_json").and_then(|s| s.as_str()).map(str::to_string)
                } else {
                    None
                };
                let _ = ch.send(ImageEvent::Progress {
                    stage,
                    completed: p.get("completed").and_then(|v| v.as_u64()),
                    total: p.get("total").and_then(|v| v.as_u64()),
                    elapsed_ms: p.get("elapsed_ms").and_then(|v| v.as_u64()).unwrap_or(0),
                    preview,
                });
            }
        }
    }
}

/// Stop the image engine if it is still the one on `port`; `ensure_image` starts a fresh one next time.
async fn stop_engine_on(app: &AppHandle, state: &AppState, port: u16) {
    let same = state.engines.lock().await.image.as_ref().map(|i| i.port) == Some(port);
    if same {
        state.stop_image(app).await;
    }
}

#[tauri::command]
pub fn cancel_image(state: State<'_, AppState>) {
    state.cancel_image();
}

#[tauri::command]
pub fn list_images(state: State<'_, AppState>) -> CmdResult<Vec<ImageRecord>> {
    state.store.list_images().map_err(err)
}

/// A stored picture as a data URL, so the UI can edit it again ("Keep editing"). `folder`: "images" (results)
/// or "uploads" (pictures that were edited). Plain file names only: nothing outside those two folders.
#[tauri::command]
pub fn load_image(state: State<'_, AppState>, folder: String, file: String) -> CmdResult<String> {
    let dir = match folder.as_str() {
        "images" => &state.paths.images,
        "uploads" => &state.paths.uploads,
        _ => return Err("unknown folder".into()),
    };
    let ok_name = !file.is_empty() && file.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') && !file.contains("..");
    if !ok_name {
        return Err("bad file name".into());
    }
    let bytes = std::fs::read(dir.join(&file)).map_err(err)?;
    let mime = match file.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "image/png",
    };
    Ok(format!("data:{mime};base64,{}", B64.encode(bytes)))
}

#[tauri::command]
pub fn delete_image(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let (file, source) = state.store.delete_image(&id).map_err(err)?;
    if let Some(f) = file {
        let _ = std::fs::remove_file(state.paths.images.join(f));
    }
    if let Some(f) = source {
        let _ = std::fs::remove_file(state.paths.uploads.join(f));
    }
    Ok(())
}

// ------------------------------------------------------------------ time estimates

/// What the UI needs to warn about slow generations before (and while) they run.
#[derive(Serialize)]
pub struct ImageEstimate {
    /// Expected seconds from clicking Generate to the finished image (engine already started).
    /// `None` when there is no data for this model on this kind of device.
    seconds: Option<u64>,
    /// Backend that will be used (the running engine's, or the one that would be picked now).
    backend: Backend,
    on_gpu: bool,
    /// true: learned from a previous generation on this PC; false: rough catalog figure.
    measured: bool,
}

/// Seconds ≈ `fixed_s` + `step_s_mp` × steps × megapixels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
struct Speed {
    fixed_s: f64,
    step_s_mp: f64,
    #[serde(default)]
    measured: bool,
}

impl Speed {
    fn seconds(&self, w: u32, h: u32, steps: u32) -> u64 {
        let mp = w as f64 * h as f64 / 1e6;
        (self.fixed_s + self.step_s_mp * steps.max(1) as f64 * mp).round().max(1.0) as u64
    }
}

#[tauri::command]
pub async fn image_estimate(
    state: State<'_, AppState>,
    model_id: Option<String>,
    width: u32,
    height: u32,
    steps: u32,
    edit: Option<bool>,
) -> CmdResult<ImageEstimate> {
    let edit = edit.unwrap_or(false);
    let id = model_id.or_else(|| state.active_id(if edit { "edit" } else { "create" })).ok_or("No image model is installed on this drive.")?;
    let entry = state.entry(&id).ok_or("Unknown image model")?;
    let backend = likely_backend(&state, &entry);
    let speed = speed_for(&state, &entry, backend, edit && entry.has("edit"));
    Ok(ImageEstimate {
        seconds: speed.map(|s| s.seconds(width, height, steps)),
        backend,
        on_gpu: backend != Backend::Cpu,
        measured: speed.map(|s| s.measured).unwrap_or(false),
    })
}

/// The backend a generation with `entry` would use right now. Mirrors `AppState::image_gpu` + `SdEngine::start`.
fn likely_backend(state: &AppState, entry: &registry::ModelEntry) -> Backend {
    if let Ok(eng) = state.engines.try_lock() {
        if let Some(i) = eng.image.as_ref().filter(|i| i.model_id == entry.id) {
            return i.backend;
        }
    }
    let failed = state.gpu_failed.lock().map(|s| s.contains(&entry.id)).unwrap_or(false);
    let gpu = if state.settings().force_cpu || failed { None } else { state.hw.image_gpu(entry.size_mb) };
    let nvidia = gpu.map(|g| g.vendor == "NVIDIA").unwrap_or(false);
    backend_order(&state.paths, "sd", "sd-server.exe", gpu.is_some(), nvidia).first().copied().unwrap_or(Backend::Cpu)
}

fn speeds_path(state: &AppState) -> std::path::PathBuf {
    state.paths.data.join("image_speed.json")
}

/// Measurements are per model, backend and device, so a drive moved to another PC doesn't reuse them.
/// `instruct`: an instruction edit, which also feeds the picture to the model as a reference (more work
/// per step than creating), so it is measured separately.
fn speed_key(state: &AppState, model_id: &str, backend: Backend, instruct: bool) -> String {
    let device = match backend {
        Backend::Cpu => state.hw.cpu_name.clone(),
        _ => state.hw.dgpu.as_ref().map(|g| g.name.clone()).unwrap_or_default(),
    };
    let task = if instruct { "|edit" } else { "" };
    format!("{model_id}{task}|{}|{}", backend.dir(), device.trim())
}

fn load_speeds(state: &AppState) -> BTreeMap<String, Speed> {
    std::fs::read_to_string(speeds_path(state)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Measured speed on this PC if we have one, else the catalog's reference figure.
fn speed_for(state: &AppState, entry: &registry::ModelEntry, backend: Backend, instruct: bool) -> Option<Speed> {
    load_speeds(state).get(&speed_key(state, &entry.id, backend, instruct)).copied().or_else(|| {
        let d = entry.defaults.as_ref()?;
        let mut s = catalog_speed(d, backend != Backend::Cpu, state.hw.threads)?;
        if instruct {
            // `defaults.edit_cost`: work of an instruction edit relative to creating (reference image tokens).
            let k = d.get("edit_cost").and_then(|v| v.as_f64()).unwrap_or(1.5);
            s.step_s_mp *= k;
        }
        Some(s)
    })
}

/// `defaults.estimate.{cpu,gpu} = { fixed_s, step_s }`: seconds measured at the default size on the
/// reference PC (Ryzen 5 2400G, 8 threads / Radeon RX 460). CPU figures are scaled by thread count.
fn catalog_speed(defaults: &Value, on_gpu: bool, threads: usize) -> Option<Speed> {
    let e = defaults.get("estimate")?.get(if on_gpu { "gpu" } else { "cpu" })?;
    let fixed = e.get("fixed_s")?.as_f64()?;
    let step = e.get("step_s")?.as_f64()?;
    let dim = |k: &str| defaults.get(k).and_then(|v| v.as_f64()).unwrap_or(512.0);
    let mp = dim("width") * dim("height") / 1e6;
    let k = if on_gpu { 1.0 } else { (8.0 / threads.max(1) as f64).clamp(0.5, 3.0) };
    Some(Speed { fixed_s: fixed * k, step_s_mp: step / mp * k, measured: false })
}

fn record_speed(state: &AppState, entry: &registry::ModelEntry, backend: Backend, req: &ImageRequest, instruct: bool, total_s: f64, sampling_s: Option<f64>) {
    let work = req.steps.max(1) as f64 * req.width as f64 * req.height as f64 / 1e6;
    let sampling = sampling_s.filter(|s| *s > 0.0 && *s <= total_s).unwrap_or(total_s);
    let now = Speed { fixed_s: (total_s - sampling).max(0.0), step_s_mp: sampling / work, measured: true };
    let mut all = load_speeds(state);
    let key = speed_key(state, &entry.id, backend, instruct);
    // Average with the previous measurement: the first run of a session also loads the weights from disk.
    let merged = match all.get(&key) {
        Some(old) if old.measured => Speed {
            fixed_s: (old.fixed_s + now.fixed_s) / 2.0,
            step_s_mp: (old.step_s_mp + now.step_s_mp) / 2.0,
            measured: true,
        },
        _ => now,
    };
    applog!("image speed {key}: total {total_s:.1}s, sampling {sampling:.1}s -> {merged:?}");
    all.insert(key, merged);
    if let Ok(s) = serde_json::to_string_pretty(&all) {
        let _ = std::fs::write(speeds_path(state), s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_estimate_scales_with_size_steps_and_threads() {
        let d = json!({ "width": 512, "height": 512, "estimate": { "cpu": { "fixed_s": 15, "step_s": 25 } } });
        let s = catalog_speed(&d, false, 8).unwrap();
        assert_eq!(s.seconds(512, 512, 4), 115);
        assert_eq!(s.seconds(512, 768, 4), 165);
        assert_eq!(catalog_speed(&d, false, 4).unwrap().seconds(512, 512, 4), 230);
        assert!(catalog_speed(&d, true, 8).is_none());
        assert!(catalog_speed(&json!({}), false, 8).is_none());
    }
}
