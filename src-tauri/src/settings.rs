use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// First-run responsibility notice accepted.
    pub accepted_notice: bool,
    /// Model the user picked; None = the recommendation for this PC.
    pub active_image: Option<String>,
    /// Never use the GPU (workaround for flaky drivers).
    pub force_cpu: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { accepted_notice: false, active_image: None, force_cpu: false }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Write-then-rename so a yanked drive never leaves a half-written settings file.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}
