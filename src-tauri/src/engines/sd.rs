//! Image generation engine: stable-diffusion.cpp `sd-server` (native async job API).

use super::{backend_order, free_port, log_tail, spawn, wait_ready, Backend};
use crate::applog;
use crate::paths::Paths;
use crate::registry::ModelEntry;
use serde_json::Value;
use std::time::Duration;
use tokio::process::Child;

pub struct SdEngine {
    pub child: Child,
    pub port: u16,
    pub model_id: String,
    pub backend: Backend,
    pub preview_modes: Vec<String>,
}

impl SdEngine {
    /// `residency_ttl`: seconds idle before sd-server unloads weights from RAM/VRAM (-1 = never).
    pub async fn start(
        paths: &Paths,
        http: &reqwest::Client,
        entry: &ModelEntry,
        use_gpu: bool,
        nvidia: bool,
        residency_ttl: i64,
    ) -> anyhow::Result<SdEngine> {
        let order = backend_order(paths, "sd", "sd-server.exe", use_gpu, nvidia);
        anyhow::ensure!(!order.is_empty(), "sd-server.exe is missing from app\\engines\\sd. Rebuild the drive.");

        let mut model_args: Vec<String> = Vec::new();
        let mut model_dir = None;
        // `tae`: tiny autoencoder. On CPU it decodes in ~1 s instead of ~80 s for the full SD1.5 VAE.
        for (role, flag) in [("model", "-m"), ("diffusion_model", "--diffusion-model"), ("llm", "--llm"), ("llm_vision", "--llm_vision"), ("vae", "--vae"), ("tae", "--tae")] {
            if let Some(p) = entry.file(&paths.models, role) {
                model_dir.get_or_insert_with(|| p.parent().map(|d| d.to_path_buf()).unwrap_or_default());
                model_args.push(flag.into());
                model_args.push(p.to_string_lossy().into());
            }
        }
        if let Some(lora_dir) = entry.file(&paths.models, "lora").and_then(|p| p.parent().map(|d| d.to_path_buf())) {
            model_args.push("--lora-model-dir".into());
            model_args.push(lora_dir.to_string_lossy().into());
            // Note: `--lora-apply-mode immediately` crashes (GGML_ASSERT cur_backend_id) with quantized
            // weights in sd.cpp master-1122, and measured no faster, so keep the default (runtime).
        }
        anyhow::ensure!(!model_args.is_empty(), "Image model '{}' has no files configured.", entry.id);
        // `defaults.tae_preview_only`: keep the full VAE for the final image, use the tiny one only for live previews.
        let preview_only = entry.defaults.as_ref().and_then(|d| d.get("tae_preview_only")).and_then(|v| v.as_bool()).unwrap_or(false);
        if preview_only && entry.files.contains_key("tae") {
            model_args.push("--taesd-preview-only".into());
        }
        // `defaults.model_args`: model switches, e.g. Qwen-Image-Edit-2511 needs qwen_image_zero_cond_t=true.
        if let Some(a) = entry.defaults.as_ref().and_then(|d| d.get("model_args")).and_then(|v| v.as_str()) {
            model_args.push("--model-args".into());
            model_args.push(a.into());
        }

        let mut last_err = anyhow::anyhow!("no backend tried");
        for backend in order {
            let exe = paths.engines.join("sd").join(backend.dir()).join("sd-server.exe");
            let port = free_port()?;
            let mut args: Vec<String> = vec![
                "--listen-ip".into(), "127.0.0.1".into(),
                "--listen-port".into(), port.to_string(),
                "--weight-residency-ttl".into(), residency_ttl.to_string(),
            ];
            // sd.cpp's own default uses fewer threads. Ryzen 5 2400G (4C/8T), SD1.5+LCM 4 steps 512², sampling:
            // default 104-124 s, -t 4 101 s, -t 6 96 s, -t 8 76-86 s. Use every hardware thread on small CPUs;
            // big or hybrid (P/E-core) CPUs keep the default.
            let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
            if backend == Backend::Cpu && (2..=8).contains(&logical) {
                args.push("--threads".into());
                args.push(logical.to_string());
            }
            if let Some(d) = &model_dir {
                args.push("--model-dir".into());
                args.push(d.to_string_lossy().into());
            }
            args.extend(model_args.iter().cloned());
            let mut sp = spawn(paths, &exe, &args, "sd-server.log")?;
            let caps_url = format!("http://127.0.0.1:{port}/sdcpp/v1/capabilities");
            match wait_ready(http, &mut sp.child, &caps_url, None, Duration::from_secs(300)).await {
                Ok(()) => {
                    let caps = match http.get(&caps_url).send().await {
                        Ok(r) => r.json::<Value>().await.ok(),
                        Err(_) => None,
                    };
                    let preview_modes = caps
                        .and_then(|v| v.get("preview_modes").cloned())
                    .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
                    .unwrap_or_default();
                    applog!("sd-server ready: model={} backend={backend:?} port={port}", entry.id);
                    return Ok(SdEngine { child: sp.child, port, model_id: entry.id.clone(), backend, preview_modes });
                }
                Err(e) => {
                    let tail = log_tail(&sp.log_path, 6);
                    applog!("sd-server failed on {backend:?}: {e}\n{tail}");
                    let _ = sp.child.kill().await;
                    last_err = anyhow::anyhow!("{e} (backend: {backend:?})\n{tail}");
                }
            }
        }
        Err(last_err)
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub async fn stop(mut self) {
        let _ = self.child.kill().await;
    }
}

/// Best live-preview mode the server offers. `tae` (tiny autoencoder: a real, full-size preview) only
/// appears when the model was started with `--tae`; otherwise `proj` (a tiny, blurry latent projection).
pub fn preview_mode(modes: &[String]) -> &'static str {
    ["tae", "proj"].into_iter().find(|m| modes.iter().any(|x| x == m)).unwrap_or("none")
}

/// The HTTP API answers. A hung server (process alive but deaf) returns false. sd-server answers HTTP
/// from its own thread, so this is also true while a job is generating.
pub async fn responsive(http: &reqwest::Client, port: u16) -> bool {
    let url = format!("http://127.0.0.1:{port}/sdcpp/v1/capabilities");
    matches!(http.get(url).timeout(Duration::from_secs(5)).send().await, Ok(r) if r.status().is_success())
}

/// Error text from a sd-server JSON reply (`{"error": {"message": ...}}` or `{"error": "..."}`).
fn error_text(v: &Value) -> String {
    match v.pointer("/error/message").or_else(|| v.get("error")) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Cancelled,
    /// Allocation failed, usually on the GPU (VRAM) or anywhere when the message doesn't say.
    Memory,
    /// sd.cpp's own system-RAM guard refused (it wants >= 1 GiB free RAM *and* commit beyond each
    /// allocation, see model_manager.cpp `ensure_host_capacity`). Moving to the CPU wouldn't help.
    HostMemory,
    /// GPU driver / Vulkan / CUDA failure.
    Gpu,
    /// sd-server process crashed or stopped answering.
    EngineDied,
    BadSize,
    Busy,
    /// Already user-readable startup problem (missing files, engine never became ready).
    Startup,
    Other,
}

pub fn classify(raw: &str) -> ErrorKind {
    let r = raw.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| r.contains(n));
    if r.trim() == "cancelled" || has(&["cancelled by client", "job cancelled"]) {
        ErrorKind::Cancelled
    } else if has(&[
        "ram graph capacity exceeded",
        "ram weight capacity exceeded",
        // What the job reports when the text encoder hit the RAM guard above (QA phase1-c).
        "prompt encoding failed",
    ]) {
        ErrorKind::HostMemory
    } else if has(&[
        "cannot make enough memory available",
        "out of memory",
        "outofdevicememory",
        "out_of_device_memory",
        "failed to allocate",
        "alloc_buffer",
        "not enough memory",
        "bad_alloc",
        // Seen on a 2 GB GPU with FLUX.2: the diffusion graph silently produced nothing (allocation failed).
        "output shape [] does not match",
    ]) {
        ErrorKind::Memory
    } else if has(&["did not become ready", "is missing", "not installed", "has no files", "no backend tried"]) {
        ErrorKind::Startup
    } else if has(&["unsupported size", "multiple of", "invalid width", "invalid height"]) {
        ErrorKind::BadSize
    } else if has(&["vk::", "vk_error", "ggml_vk", "vulkan error", "device lost", "devicelost", "cuda error"]) {
        ErrorKind::Gpu
    } else if has(&["stopped unexpectedly", "engine exited", "connection refused", "connection reset", "error sending request"]) {
        ErrorKind::EngineDied
    } else if has(&["queue is full", "too many pending"]) {
        ErrorKind::Busy
    } else {
        ErrorKind::Other
    }
}

/// Worth retrying on the CPU when it happened on a GPU backend: memory, driver, or the engine dying.
/// Bad parameters, rejected requests and ordinary job failures are not.
pub fn gpu_may_be_cause(raw: &str) -> bool {
    matches!(classify(raw), ErrorKind::Memory | ErrorKind::Gpu | ErrorKind::EngineDied)
}

/// Turn a raw engine error into one short sentence for the user. The raw text goes to the log.
pub fn friendly_error(raw: &str) -> String {
    match classify(raw) {
        ErrorKind::Cancelled => "Cancelled".into(),
        ErrorKind::Memory | ErrorKind::HostMemory => "Not enough memory for this image. Try a smaller size, close other programs, or use a lighter model.".into(),
        ErrorKind::Gpu => "The graphics card driver reported an error.".into(),
        ErrorKind::EngineDied => "The image engine stopped unexpectedly (often from running out of memory). It will restart on the next try.".into(),
        ErrorKind::BadSize => "The model can't make an image at this size. Pick one of the suggested sizes.".into(),
        ErrorKind::Busy => "The image engine is busy. Try again in a moment.".into(),
        // Already written for people (SdEngine::start / AppState::ensure_image); keep the first line only.
        ErrorKind::Startup => raw.lines().next().unwrap_or(raw).to_string(),
        ErrorKind::Other => "Image generation failed. See data\\logs\\app.log for details.".into(),
    }
}

pub async fn submit(http: &reqwest::Client, port: u16, body: &Value) -> anyhow::Result<String> {
    let r = http.post(format!("http://127.0.0.1:{port}/sdcpp/v1/img_gen")).json(body).send().await?;
    let status = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        anyhow::bail!("image request rejected ({status}) {}", error_text(&v));
    }
    v.get("id").and_then(|i| i.as_str()).map(str::to_string).ok_or_else(|| anyhow::anyhow!("no job id returned"))
}

pub async fn job(http: &reqwest::Client, port: u16, id: &str) -> anyhow::Result<Value> {
    let r = http
        .get(format!("http://127.0.0.1:{port}/sdcpp/v1/jobs/{id}"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("Lost connection to the image engine: {e}"))?;
    let status = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    anyhow::ensure!(status.is_success(), "image job {id} unavailable ({status}) {}", error_text(&v));
    Ok(v)
}

/// Text of a failed job (`error.message`, falling back to the code).
pub fn job_error(job: &Value) -> String {
    let t = error_text(job);
    if t.is_empty() { "generation failed".into() } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_known_errors() {
        assert!(friendly_error("execution engine cannot make enough memory available for segment 3").starts_with("Not enough memory"));
        assert!(friendly_error("line 59, column 14: diffusion output shape [] does not match input [48, 48, 128, 1]").starts_with("Not enough memory"));
        assert_eq!(friendly_error("Cancelled"), "Cancelled");
        assert_eq!(friendly_error("job cancelled by client"), "Cancelled");
        assert!(friendly_error("image engine stopped unexpectedly: Lost connection to the image engine: error sending request").contains("restart"));
        assert!(friendly_error("engine did not become ready within 300s (backend: Vulkan)").starts_with("engine did not"));
        assert!(friendly_error("something odd").contains("app.log"));
    }

    #[test]
    fn only_gpu_type_failures_fall_back_to_cpu() {
        assert!(gpu_may_be_cause("execution engine cannot make enough memory available"));
        assert!(gpu_may_be_cause("ggml_vulkan: vk::DeviceLostError"));
        assert!(gpu_may_be_cause("image engine stopped unexpectedly: connection refused"));
        assert!(!gpu_may_be_cause("image request rejected (400 Bad Request) invalid sample_method"));
        assert!(!gpu_may_be_cause("generate_image returned empty results"));
        assert!(!gpu_may_be_cause("Cancelled"));
        assert!(!gpu_may_be_cause("engine did not become ready within 300s (backend: Vulkan)"));
        // System-RAM guard: the CPU needs even more RAM, so don't demote.
        assert!(!gpu_may_be_cause("line 49, column 21: prompt encoding failed"));
        assert!(friendly_error("line 49, column 21: prompt encoding failed").starts_with("Not enough memory"));
    }

    #[test]
    fn prefers_tae_preview() {
        let m = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(preview_mode(&m(&["none", "proj", "tae", "vae"])), "tae");
        assert_eq!(preview_mode(&m(&["none", "proj", "vae"])), "proj");
        assert_eq!(preview_mode(&m(&[])), "none");
    }

    #[test]
    fn reads_error_shapes() {
        assert_eq!(job_error(&serde_json::json!({"error": {"code": "x", "message": "boom"}})), "boom");
        assert_eq!(job_error(&serde_json::json!({"error": "plain"})), "plain");
        assert_eq!(job_error(&serde_json::json!({"error": null})), "generation failed");
    }
}

pub async fn cancel(http: &reqwest::Client, port: u16, id: &str) {
    let _ = http.post(format!("http://127.0.0.1:{port}/sdcpp/v1/jobs/{id}/cancel")).send().await;
}
