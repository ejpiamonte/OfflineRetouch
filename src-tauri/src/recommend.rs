//! Decides which image models fit this PC, how long they will take, and which one to recommend.
//!
//! # Policy
//!
//! Each model gets a [`Fit`], checked in this order:
//! 1. **Too large**: estimated memory exceeds [`budget_mb`].
//! 2. **Slow**: the catalog says it is built for PCs with more RAM than this one has installed.
//! 3. **Slow**: a large (FLUX-class) model with no graphics card it can use. On a CPU that is
//!    many minutes per image (FLUX.2 klein: ~27 min at 768 px on a 4-core Ryzen 5 2400G).
//! 4. Otherwise **Good**.
//!
//! Models are recommended per task:
//! - **edit**: change a picture you give it. Models with `edit` (follows plain instructions, e.g.
//!   FLUX.2 klein, Qwen-Image-Edit) or `retouch` (redraws the picture or a painted area, e.g. SD 1.5).
//! - **create**: a new picture from a description (`txt2img`).
//!
//! The pick for a task is the most capable (highest tier, then largest) installed model that is Good
//! and whose tier is not above the PC's tier. If none is Good, it is the smallest (= fastest) installed
//! model that is not too large. The user's explicit choice always wins ([`pick_active`]).

use crate::hardware::{Hardware, Tier};
use crate::registry::ModelEntry;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Good,
    Slow,
    TooLarge,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelView {
    #[serde(flatten)]
    pub entry: ModelEntry,
    pub fit: Fit,
    /// Recommended for editing pictures on this PC.
    pub recommended: bool,
    /// Recommended for creating new pictures on this PC.
    pub recommended_create: bool,
    pub reason: String,
    pub est_memory_mb: u64,
}

/// Effective CPU speed scale: Ryzen 5 2400G (4 cores, AVX2) is 1.0.
const CPU_MAX_CORES: usize = 8;
const NO_AVX2_FACTOR: f64 = 0.6;
/// Image models up to this size (SD1.5-class) run on 2 GB cards and in minutes on the CPU.
const SMALL_IMAGE_MB: u64 = 4000;

/// Memory the models may use: physical RAM minus what Windows and apps need, plus usable VRAM.
pub fn budget_mb(hw: &Hardware, force_cpu: bool) -> u64 {
    let reserve = if hw.ram_total_mb <= 9 * 1024 { 2600 } else { 3500 };
    let gpu = if force_cpu { 0 } else { hw.useful_gpu().map(|g| g.vram_mb * 8 / 10).unwrap_or(0) };
    hw.ram_total_mb.saturating_sub(reserve) + gpu
}

pub fn image_memory_mb(entry: &ModelEntry) -> u64 {
    entry.size_mb * 115 / 100 + 900
}

/// Can this model do `task` ("edit" or "create")?
pub fn can(entry: &ModelEntry, task: &str) -> bool {
    match task {
        "edit" => entry.has("edit") || entry.has("retouch"),
        _ => entry.has("txt2img"),
    }
}

/// Estimated minutes per image on the CPU at the model's default size and steps.
/// Anchors (Ryzen 5 2400G, 4 cores): SD1.5 + LCM 512x512, 6 steps: 165-244 s;
/// FLUX.2 klein 4B (5050 MB) 768x768, 4 steps: ~27 min. Larger models scale with size.
pub fn image_cpu_minutes(hw: &Hardware, e: &ModelEntry) -> f64 {
    let d = e.defaults.as_ref();
    let num = |k: &str, dflt: f64| d.and_then(|d| d.get(k)).and_then(|v| v.as_f64()).filter(|v| *v > 0.0).unwrap_or(dflt);
    let cpu = 4.0 / hw.cores.clamp(1, CPU_MAX_CORES) as f64 / if hw.avx2 { 1.0 } else { NO_AVX2_FACTOR };
    if e.size_mb <= SMALL_IMAGE_MB {
        let (w, h, steps) = (num("width", 512.0), num("height", 512.0), num("steps", 6.0));
        3.4 * (w * h / (512.0 * 512.0)) * (steps / 6.0) * cpu
    } else {
        let (w, h, steps) = (num("width", 768.0), num("height", 768.0), num("steps", 4.0));
        27.0 * (e.size_mb as f64 / 5050.0) * (w * h / (768.0 * 768.0)) * (steps / 4.0) * cpu
    }
}

/// "10–30 minutes" / "1–4 hours" around an estimate (which is closer to the slow end).
fn time_range(est_min: f64) -> String {
    let (lo, hi) = (est_min * 0.4, est_min * 1.1);
    if hi > 90.0 {
        let lo_h = (lo / 60.0).floor().max(1.0);
        let hi_h = (hi / 60.0).ceil().max(lo_h + 1.0);
        format!("{lo_h:.0}–{hi_h:.0} hours")
    } else if hi > 10.0 {
        let lo_m = if lo >= 5.0 { (lo / 5.0).floor() * 5.0 } else { lo.floor().max(1.0) };
        format!("{lo_m:.0}–{:.0} minutes", (hi / 5.0).ceil() * 5.0)
    } else {
        let lo_m = lo.floor().max(1.0);
        format!("{lo_m:.0}–{:.0} minutes", hi.ceil().max(lo_m + 1.0))
    }
}

fn about_minutes(m: f64) -> String {
    if m < 1.5 {
        "about a minute".to_string()
    } else {
        format!("about {:.0} minutes", m.round())
    }
}

/// GPU name for people: "Radeon(TM) RX 460 Graphics" -> "Radeon RX 460 Graphics".
fn pretty(name: &str) -> String {
    name.replace("(TM)", "").replace("(tm)", "").replace("(R)", "").replace("(r)", "").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

fn image_view(hw: &Hardware, force_cpu: bool, budget: u64, m: &ModelEntry) -> (Fit, String) {
    let need = image_memory_mb(m);
    let installed_gb = hw.ram_installed_mb as f64 / 1024.0;
    let gpu = if force_cpu { None } else { hw.image_gpu(m.size_mb) };
    if need > budget {
        (Fit::TooLarge, format!("Needs about {} of memory; this PC can spare about {}.", gb(need), gb(budget)))
    } else if installed_gb + 0.5 < m.min_ram_gb {
        (Fit::Slow, format!("Made for PCs with {:.0} GB+ of memory. It will run, but may be slow and squeeze other apps.", m.min_ram_gb))
    } else if let Some(g) = gpu {
        (Fit::Good, format!("Runs on the graphics card ({}).", pretty(&g.name)))
    } else if m.size_mb <= SMALL_IMAGE_MB {
        (Fit::Good, format!("Runs on the processor: {} per image.", about_minutes(image_cpu_minutes(hw, m))))
    } else {
        let why = match &hw.dgpu {
            _ if force_cpu => "Graphics card is turned off in Settings".to_string(),
            Some(g) => format!("The graphics card ({}, {:.0} GB) is too small for this model", pretty(&g.name), g.vram_mb as f64 / 1024.0),
            None => "No suitable graphics card".to_string(),
        };
        (Fit::Slow, format!("{why}: expect {} per image.", time_range(image_cpu_minutes(hw, m))))
    }
}

/// Index of the model to recommend for `task`, if any.
fn pick(hw: &Hardware, views: &[ModelView], task: &str) -> Option<usize> {
    let usable = |v: &ModelView| v.entry.installed && can(&v.entry, task);
    views
        .iter()
        .enumerate()
        .filter(|(_, v)| usable(v) && v.fit == Fit::Good && !v.entry.user_added)
        .filter(|(_, v)| v.entry.tier.as_deref().and_then(Tier::from_str).map(|t| t <= hw.tier).unwrap_or(true))
        .max_by_key(|(_, v)| (v.entry.tier.as_deref().and_then(Tier::from_str).unwrap_or(Tier::Low), v.entry.size_mb))
        .map(|(i, _)| i)
        .or_else(|| {
            // Nothing fits comfortably: fall back to the smallest (fastest) installed model for the task.
            views.iter().enumerate().filter(|(_, v)| usable(v) && v.fit != Fit::TooLarge).min_by_key(|(_, v)| v.entry.size_mb).map(|(i, _)| i)
        })
}

pub fn assess(hw: &Hardware, force_cpu: bool, models: &[ModelEntry]) -> Vec<ModelView> {
    let budget = budget_mb(hw, force_cpu);
    let mut views: Vec<ModelView> = models
        .iter()
        .map(|m| {
            let (fit, reason) = image_view(hw, force_cpu, budget, m);
            ModelView { entry: m.clone(), fit, recommended: false, recommended_create: false, reason, est_memory_mb: image_memory_mb(m) }
        })
        .collect();
    if let Some(i) = pick(hw, &views, "edit") {
        views[i].recommended = true;
    }
    if let Some(i) = pick(hw, &views, "create") {
        views[i].recommended_create = true;
    }
    // Instruction editors skipped only for speed do something the pick can't: say so.
    if let Some(rec) = views.iter().find(|v| v.recommended).map(|v| (v.entry.has("edit"), v.entry.name.clone())) {
        if !rec.0 {
            for v in views.iter_mut().filter(|v| v.entry.has("edit") && v.entry.installed && v.fit == Fit::Slow) {
                v.reason.push_str(&format!(" Unlike {}, it follows plain instructions (\"make the background blue\"): pick it if you don't mind waiting.", rec.1));
            }
        }
    }
    views
}

/// Model for `task`: the user's choice if it is installed, can do the task and is not too large; else the recommendation.
pub fn pick_active(views: &[ModelView], task: &str, chosen: Option<&str>) -> Option<String> {
    if let Some(id) = chosen {
        if views.iter().any(|v| v.entry.id == id && v.entry.installed && v.fit != Fit::TooLarge && can(&v.entry, task)) {
            return Some(id.to_string());
        }
    }
    views
        .iter()
        .find(|v| if task == "edit" { v.recommended } else { v.recommended_create })
        .map(|v| v.entry.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{is_integrated, Gpu};
    use serde_json::json;

    // ---------- catalog (sizes and limits from tools/catalog.source.json)

    fn catalog() -> Vec<ModelEntry> {
        let v = json!([
            { "id": "sd15-lcm", "name": "Stable Diffusion 1.5 + LCM (fast)", "kind": "image", "tier": "low",
              "capabilities": ["txt2img", "retouch", "inpaint"], "min_ram_gb": 6, "size_mb": 3215,
              "files": { "model": "image/sd15-lcm/sd15-q8_0.gguf" },
              "defaults": { "width": 512, "height": 512, "steps": 6, "cfg": 1, "sampler": "lcm" } },
            { "id": "flux2-klein-4b", "name": "FLUX.2 klein 4B", "kind": "image", "tier": "mid",
              "capabilities": ["txt2img", "edit"], "min_ram_gb": 12, "size_mb": 5050,
              "files": { "diffusion_model": "image/flux2-klein-4b/flux-2-klein-4b-Q4_0.gguf" },
              "defaults": { "width": 768, "height": 768, "steps": 4, "cfg": 1, "sampler": "euler" } },
            { "id": "qwen-image-edit", "name": "Qwen-Image-Edit", "kind": "image", "tier": "high",
              "capabilities": ["edit"], "min_ram_gb": 32, "size_mb": 17800,
              "files": { "diffusion_model": "image/qwen-image-edit/q.gguf" },
              "defaults": { "width": 1024, "height": 1024, "steps": 8, "cfg": 1, "sampler": "euler" } },
            { "id": "z-image-turbo", "name": "Z-Image Turbo", "kind": "image", "tier": "high",
              "capabilities": ["txt2img"], "min_ram_gb": 24, "size_mb": 9250,
              "files": { "diffusion_model": "image/z-image-turbo/z.gguf" },
              "defaults": { "width": 1024, "height": 1024, "steps": 8, "cfg": 1, "sampler": "euler" } }
        ]);
        let mut models: Vec<ModelEntry> = serde_json::from_value(v).unwrap();
        for m in models.iter_mut() {
            m.installed = true;
        }
        models
    }

    fn gpu(name: &str, vendor: &str, vram_mb: u64, cpu: &str) -> Gpu {
        Gpu { name: name.into(), vendor: vendor.into(), vram_mb, shared_mb: 4096, integrated: is_integrated(name, vendor, vram_mb, cpu) }
    }

    fn hw(cpu: &str, cores: usize, avx2: bool, installed_gb: u64, usable_mb: u64, gpus: &[(&str, &str, u64)]) -> Hardware {
        let gpus = gpus.iter().map(|(n, v, m)| gpu(n, v, *m, cpu)).collect();
        Hardware::from_parts(cpu.into(), cores, cores * 2, avx2, installed_gb * 1024, usable_mb, gpus)
    }

    fn pc_8gb_igpu() -> Hardware {
        hw("Intel(R) Core(TM) i5-8250U CPU @ 1.60GHz", 4, true, 8, 7_850, &[("Intel(R) UHD Graphics 620", "Intel", 128)])
    }
    /// This dev box: Ryzen 5 2400G, 16 GB, RX 460 2 GB.
    fn pc_16gb_rx460() -> Hardware {
        hw("AMD Ryzen 5 2400G with Radeon Vega Graphics", 4, true, 16, 16_306, &[("Radeon(TM) RX 460 Graphics", "AMD", 2026)])
    }
    fn pc_16gb_nvidia8() -> Hardware {
        hw("12th Gen Intel(R) Core(TM) i5-12400", 6, true, 16, 16_200, &[("Intel(R) UHD Graphics 730", "Intel", 128), ("NVIDIA GeForce RTX 3060 Ti", "NVIDIA", 8192)])
    }
    fn pc_32gb_12gb() -> Hardware {
        hw("AMD Ryzen 7 5800X 8-Core Processor", 8, true, 32, 32_700, &[("NVIDIA GeForce RTX 3060", "NVIDIA", 12288)])
    }
    fn pc_64gb_24gb() -> Hardware {
        hw("AMD Ryzen 9 7950X 16-Core Processor", 16, true, 64, 65_300, &[("NVIDIA GeForce RTX 4090", "NVIDIA", 24564)])
    }

    fn view<'a>(views: &'a [ModelView], id: &str) -> &'a ModelView {
        views.iter().find(|v| v.entry.id == id).unwrap()
    }
    fn rec(views: &[ModelView], task: &str) -> Option<String> {
        let r: Vec<_> = views.iter().filter(|v| if task == "edit" { v.recommended } else { v.recommended_create }).collect();
        assert!(r.len() <= 1, "more than one recommended for {task}");
        r.first().map(|v| v.entry.id.clone())
    }

    #[test]
    fn low_tier_uses_sd15_for_everything() {
        let v = assess(&pc_8gb_igpu(), false, &catalog());
        assert_eq!(view(&v, "sd15-lcm").fit, Fit::Good);
        assert_eq!(view(&v, "flux2-klein-4b").fit, Fit::TooLarge);
        assert_eq!(rec(&v, "edit").as_deref(), Some("sd15-lcm"));
        assert_eq!(rec(&v, "create").as_deref(), Some("sd15-lcm"));
    }

    #[test]
    fn this_box_recommends_sd15_and_explains_klein() {
        let v = assess(&pc_16gb_rx460(), false, &catalog());
        assert_eq!(view(&v, "sd15-lcm").fit, Fit::Good);
        assert_eq!(view(&v, "flux2-klein-4b").fit, Fit::Slow);
        assert_eq!(rec(&v, "edit").as_deref(), Some("sd15-lcm"));
        let r = &view(&v, "flux2-klein-4b").reason;
        assert!(r.starts_with("The graphics card (Radeon RX 460 Graphics, 2 GB) is too small"), "{r}");
        assert!(r.contains("follows plain instructions"), "{r}");
        // The user can still choose it for editing.
        assert_eq!(pick_active(&v, "edit", Some("flux2-klein-4b")).as_deref(), Some("flux2-klein-4b"));
    }

    #[test]
    fn mid_gpu_gets_instruction_editor() {
        let v = assess(&pc_16gb_nvidia8(), false, &catalog());
        assert_eq!(view(&v, "flux2-klein-4b").fit, Fit::Good);
        assert_eq!(rec(&v, "edit").as_deref(), Some("flux2-klein-4b"));
        assert_eq!(rec(&v, "create").as_deref(), Some("flux2-klein-4b"));
        assert_eq!(view(&v, "qwen-image-edit").fit, Fit::TooLarge);
        assert!(!view(&v, "flux2-klein-4b").reason.contains("plain instructions"));
    }

    #[test]
    fn high_tier() {
        let v = assess(&pc_32gb_12gb(), false, &catalog());
        assert_eq!(view(&v, "qwen-image-edit").fit, Fit::Good, "{}", view(&v, "qwen-image-edit").reason);
        assert_eq!(rec(&v, "edit").as_deref(), Some("qwen-image-edit"));
        assert_eq!(rec(&v, "create").as_deref(), Some("z-image-turbo"));
        let v = assess(&pc_64gb_24gb(), false, &catalog());
        assert_eq!(rec(&v, "edit").as_deref(), Some("qwen-image-edit"));
    }

    #[test]
    fn task_rules() {
        let v = assess(&pc_32gb_12gb(), false, &catalog());
        // A create-only model is never used for editing, and an edit-only model never for creating.
        assert_eq!(pick_active(&v, "edit", Some("z-image-turbo")).as_deref(), Some("qwen-image-edit"));
        assert_eq!(pick_active(&v, "create", Some("qwen-image-edit")).as_deref(), Some("z-image-turbo"));
        assert_eq!(pick_active(&v, "create", Some("sd15-lcm")).as_deref(), Some("sd15-lcm"));
        assert_eq!(pick_active(&v, "edit", Some("gone")).as_deref(), Some("qwen-image-edit"));
    }

    #[test]
    fn nothing_installed() {
        let mut cat = catalog();
        cat.iter_mut().for_each(|m| m.installed = false);
        let v = assess(&pc_16gb_rx460(), false, &cat);
        assert_eq!(rec(&v, "edit"), None);
        assert_eq!(rec(&v, "create"), None);
    }

    #[test]
    fn budgets_and_times() {
        assert_eq!(budget_mb(&pc_8gb_igpu(), false), 7_850 - 2600, "iGPU VRAM never counts");
        assert_eq!(budget_mb(&pc_16gb_nvidia8(), false), 16_200 - 3500 + 8192 * 8 / 10);
        assert_eq!(budget_mb(&pc_16gb_nvidia8(), true), 16_200 - 3500);
        let sd = image_cpu_minutes(&pc_16gb_rx460(), &catalog()[0]);
        assert!((2.5..=4.5).contains(&sd), "{sd}");
        assert_eq!(time_range(4.0), "1–5 minutes");
        assert_eq!(time_range(176.0), "1–4 hours");
    }

    /// Recommendations for this PC from the test drive's real catalog. Run:
    /// cargo test assess_this_pc -- --ignored --nocapture   (set RETOUCH_MODELS to use another models dir)
    #[test]
    #[ignore]
    fn assess_this_pc() {
        let dir = std::env::var("RETOUCH_MODELS").unwrap_or_else(|_| r"E:\OfflineRetouch-Drive\models".into());
        let hw = Hardware::probe();
        let models = crate::registry::scan(std::path::Path::new(&dir));
        println!("{} | {} cores | {} MB | {:?} | dgpu {:?}", hw.cpu_name, hw.cores, hw.ram_installed_mb, hw.tier, hw.dgpu.as_ref().map(|g| &g.name));
        for v in assess(&hw, false, &models) {
            let star = if v.recommended { "E" } else { " " };
            let star2 = if v.recommended_create { "C" } else { " " };
            println!("{star}{star2} {:<16} inst={:<5} {:?} mem={}MB  {}", v.entry.id, v.entry.installed, v.fit, v.est_memory_mb, v.reason);
        }
    }
}
