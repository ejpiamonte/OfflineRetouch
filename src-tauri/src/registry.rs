//! Model registry: `models/catalog.json` (the models shipped on the drive).

use crate::applog;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
    /// Always "image" in OfflineRetouch.
    pub kind: String,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub license_url: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Minimum total system RAM (GB) for a good experience.
    #[serde(default)]
    pub min_ram_gb: f64,
    /// Generation defaults (width, height, steps, cfg, sampler, lora, sizes, strength, max_side).
    #[serde(default)]
    pub defaults: Option<serde_json::Value>,
    /// role -> path relative to `models/` (model | diffusion_model, llm, vae, tae, lora)
    pub files: BTreeMap<String, String>,
    #[serde(default)]
    pub user_added: bool,
    /// Listed but never run on real hardware yet; the UI says so.
    #[serde(default)]
    pub untested: bool,
    // ---- computed at scan time
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub size_mb: u64,
}

impl ModelEntry {
    pub fn has(&self, cap: &str) -> bool {
        self.capabilities.iter().any(|c| c == cap)
    }
    pub fn file(&self, models_dir: &Path, role: &str) -> Option<PathBuf> {
        self.files.get(role).map(|rel| models_dir.join(rel))
    }
}

#[derive(Deserialize)]
struct CatalogFile {
    models: Vec<ModelEntry>,
}

pub fn scan(models_dir: &Path) -> Vec<ModelEntry> {
    let mut out: Vec<ModelEntry> = Vec::new();

    let catalog_path = models_dir.join("catalog.json");
    match fs::read_to_string(&catalog_path) {
        Ok(s) => match serde_json::from_str::<CatalogFile>(s.trim_start_matches('\u{feff}')) {
            Ok(c) => out.extend(c.models.into_iter().filter(|m| m.kind == "image")),
            Err(e) => applog!("catalog.json parse error: {e}"),
        },
        Err(_) => applog!("no catalog.json at {}", catalog_path.display()),
    }

    for m in out.iter_mut() {
        let mut total = 0u64;
        let mut all = !m.files.is_empty();
        for rel in m.files.values() {
            match fs::metadata(models_dir.join(rel)) {
                Ok(md) => total += md.len(),
                Err(_) => all = false,
            }
        }
        m.installed = all;
        // Keep the catalog's size for models that aren't on the drive, so the UI can show what they need.
        if all || m.size_mb == 0 {
            m.size_mb = total / 1_048_576;
        }
    }

    out
}
