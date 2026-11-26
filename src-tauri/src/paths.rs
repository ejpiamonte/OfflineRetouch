//! Drive layout. Everything the app reads or writes lives under the drive root,
//! so the host PC is left untouched (no %APPDATA%, no registry, no host temp files).

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Paths {
    pub root: PathBuf,
    pub engines: PathBuf,
    pub webview2_runtime: PathBuf,
    pub models: PathBuf,
    pub data: PathBuf,
    pub logs: PathBuf,
    pub tmp: PathBuf,
    pub images: PathBuf,
    pub uploads: PathBuf,
    pub webview: PathBuf,
    pub licenses: PathBuf,
}

impl Paths {
    pub fn resolve() -> Paths {
        let root = resolve_root();
        let data = root.join("data");
        Paths {
            engines: root.join("app").join("engines"),
            webview2_runtime: root.join("app").join("webview2"),
            models: root.join("models"),
            logs: data.join("logs"),
            tmp: data.join("tmp"),
            images: data.join("images"),
            uploads: data.join("uploads"),
            webview: data.join("webview"),
            licenses: root.join("licenses"),
            data,
            root,
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for d in [
            &self.models, &self.data, &self.logs, &self.tmp, &self.images, &self.uploads, &self.webview,
        ] {
            fs::create_dir_all(d)?;
        }
        fs::create_dir_all(self.models.join("image"))?;
        // Stale temp files from a previous session (e.g. drive pulled out mid-run).
        if let Ok(rd) = fs::read_dir(&self.tmp) {
            for e in rd.flatten() {
                let p = e.path();
                let _ = if p.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) };
            }
        }
        Ok(())
    }
}

/// Root = folder containing `Start AI.exe`.
/// Overrides: `RETOUCH_ROOT` env var, or (debug builds only) `RETOUCH_ROOT=` in `<repo>/.env.local`.
fn resolve_root() -> PathBuf {
    if let Ok(r) = std::env::var("RETOUCH_ROOT") {
        if !r.trim().is_empty() {
            return PathBuf::from(r.trim());
        }
    }
    #[cfg(debug_assertions)]
    {
        let env_file = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".env.local");
        if let Ok(s) = fs::read_to_string(env_file) {
            for line in s.lines() {
                if let Some(v) = line.trim().strip_prefix("RETOUCH_ROOT=") {
                    return PathBuf::from(v.trim());
                }
            }
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ------------------------------------------------------------------ app log

static LOG: OnceLock<Mutex<File>> = OnceLock::new();

pub fn init_log(paths: &Paths) {
    let path = paths.logs.join("app.log");
    if fs::metadata(&path).map(|m| m.len() > 5 * 1024 * 1024).unwrap_or(false) {
        let _ = fs::rename(&path, paths.logs.join("app.old.log"));
    }
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = LOG.set(Mutex::new(f));
    }
}

pub fn log(msg: impl AsRef<str>) {
    let line = format!("[{}] {}\n", now_ms(), msg.as_ref());
    #[cfg(debug_assertions)]
    eprint!("{line}");
    if let Some(m) = LOG.get() {
        if let Ok(mut f) = m.lock() {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

#[macro_export]
macro_rules! applog {
    ($($arg:tt)*) => { $crate::paths::log(format!($($arg)*)) };
}
