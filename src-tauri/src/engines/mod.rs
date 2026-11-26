//! Child-process engines (sd-server). Each runs on 127.0.0.1 with a random port.
//! All children are put in a Windows Job Object so they die with the app, even on a crash.
pub mod sd;

use crate::applog;
use crate::paths::Paths;
use serde::Serialize;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Cuda,
    Vulkan,
    Cpu,
}

impl Backend {
    pub fn dir(&self) -> &'static str {
        match self {
            Backend::Cuda => "cuda",
            Backend::Vulkan => "vulkan",
            Backend::Cpu => "cpu",
        }
    }
}

/// Backends to try, fastest first, limited to builds present on the drive.
pub fn backend_order(paths: &Paths, engine: &str, exe: &str, use_gpu: bool, nvidia: bool) -> Vec<Backend> {
    let mut order = Vec::new();
    if use_gpu {
        if nvidia {
            order.push(Backend::Cuda);
        }
        order.push(Backend::Vulkan);
    }
    order.push(Backend::Cpu);
    order.into_iter().filter(|b| paths.engines.join(engine).join(b.dir()).join(exe).is_file()).collect()
}

pub fn free_port() -> std::io::Result<u16> {
    let l = std::net::TcpListener::bind("127.0.0.1:0")?;
    Ok(l.local_addr()?.port())
}

pub struct Spawned {
    pub child: Child,
    pub log_path: PathBuf,
}

pub fn spawn(paths: &Paths, exe: &Path, args: &[String], log_name: &str) -> anyhow::Result<Spawned> {
    let log_path = paths.logs.join(log_name);
    let log = File::create(&log_path)?;
    let log2 = log.try_clone()?;
    applog!("spawn {} {}", exe.display(), redact(args).join(" "));
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(&paths.tmp)
        .env("TEMP", &paths.tmp)
        .env("TMP", &paths.tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log2))
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn()?;
    #[cfg(windows)]
    job::assign(&child);
    Ok(Spawned { child, log_path })
}

fn redact(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut hide = false;
    for a in args {
        out.push(if hide { "***".to_string() } else { a.clone() });
        hide = a == "--api-key";
    }
    out
}

/// Last lines of an engine log, for error messages shown to the user.
pub fn log_tail(path: &Path, lines: usize) -> String {
    let s = std::fs::read_to_string(path).unwrap_or_default();
    let v: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

/// Poll `url` until it returns 200, the process exits, or the timeout passes.
pub async fn wait_ready(
    http: &reqwest::Client,
    child: &mut Child,
    url: &str,
    bearer: Option<&str>,
    timeout: Duration,
) -> anyhow::Result<()> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            anyhow::bail!("engine exited during startup ({status})");
        }
        let mut req = http.get(url).timeout(Duration::from_secs(3));
        if let Some(k) = bearer {
            req = req.bearer_auth(k);
        }
        if let Ok(r) = req.send().await {
            if r.status().is_success() {
                return Ok(());
            }
        }
        if start.elapsed() > timeout {
            anyhow::bail!("engine did not become ready within {}s", timeout.as_secs());
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

#[cfg(windows)]
pub mod job {
    use std::sync::OnceLock;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    // HANDLE is not Send/Sync; keep the raw value. The handle is intentionally never closed:
    // the OS closes it when this process ends, which kills every engine in the job.
    static JOB: OnceLock<usize> = OnceLock::new();

    fn job() -> Option<HANDLE> {
        let raw = *JOB.get_or_init(|| unsafe {
            let Ok(h) = CreateJobObjectW(None, PCWSTR::null()) else { return 0 };
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok.is_err() {
                return 0;
            }
            h.0 as usize
        });
        (raw != 0).then(|| HANDLE(raw as *mut core::ffi::c_void))
    }

    pub fn assign(child: &tokio::process::Child) {
        if let (Some(j), Some(h)) = (job(), child.raw_handle()) {
            unsafe {
                let _ = AssignProcessToJobObject(j, HANDLE(h as *mut core::ffi::c_void));
            }
        }
    }
}
