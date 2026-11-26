// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod engines;
mod image_cmds;
mod hardware;
mod paths;
mod recommend;
mod registry;
mod settings;
mod state;
mod store;

use std::path::Path;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

/// WebView2 ships with Windows 11 and almost every Windows 10. If it's missing,
/// use the fixed-version runtime from <drive>\app\webview2 (optional on the drive).
fn webview2_installed() -> bool {
    let mut candidates = vec![
        r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application".to_string(),
        r"C:\Program Files\Microsoft\EdgeWebView\Application".to_string(),
    ];
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(format!(r"{local}\Microsoft\EdgeWebView\Application"));
    }
    candidates.iter().any(|c| Path::new(c).is_dir())
}

/// On Windows 10, Fixed Version runtimes 120+ run the renderer in an AppContainer, which needs read access
/// for ALL APPLICATION PACKAGES (S-1-15-2-1) and ALL RESTRICTED APPLICATION PACKAGES (S-1-15-2-2).
/// build-drive.ps1 grants this on NTFS, but copying the drive folder elsewhere drops the grant, so repeat it.
/// Harmless no-op failure on exFAT/FAT (no permissions) or read-only media.
fn grant_appcontainer_read(dir: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let sysroot = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let status = std::process::Command::new(Path::new(&sysroot).join("System32").join("icacls.exe"))
        .arg(dir)
        .args(["/grant", "*S-1-15-2-2:(OI)(CI)(RX)", "*S-1-15-2-1:(OI)(CI)(RX)", "/Q"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    applog!("webview2 runtime ACL grant: {:?}", status.map(|s| s.code()));
}

/// WebView2 command-line switches. The UI never needs the network (it talks to the Rust core over
/// Tauri IPC, which is intercepted in-process), so we switch off every background service that could
/// phone Microsoft or Google endpoints and make DNS fail for anything except localhost.
/// Passing our own args replaces wry's defaults, so its three disabled features are repeated here.
/// `RETOUCH_WEBVIEW_DEFAULT_ARGS=1` restores wry's defaults (for diagnosing network behaviour).
const WEBVIEW2_ARGS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,",
    "AutofillServerCommunication,OptimizationHints,OptimizationHintsFetching,MediaRouter,",
    "Translate,msEdgeTranslate,msImplicitSignin,msEdgeShoppingAssistant,msDiagnosticDataForwarding",
    " --disable-background-networking",
    " --disable-component-update",
    " --disable-domain-reliability",
    " --disable-client-side-phishing-detection",
    " --disable-sync",
    " --no-pings",
    " --dns-prefetch-disable",
    " --host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE *.localhost\""
);

/// One app per drive. A second "OfflineRetouch.exe" (double double-click) would load the models twice, wipe the
/// first instance's data\tmp and write history.db concurrently, so it focuses the running window and exits.
/// Must run before `ensure_dirs()` (which clears data\tmp). The named mutex lives until the process ends,
/// and Windows releases it even when the process is killed.
fn single_instance_or_exit(paths: &paths::Paths) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };
    // Per drive root, so the name is stable for this drive but two different drives don't collide.
    let key = paths.root.to_string_lossy().to_lowercase();
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let name = HSTRING::from(format!("Local\\OfflineRetouch-{hash:016x}"));
    // The handle is deliberately never closed (HANDLE has no Drop), so the mutex lives as long as we do.
    // If creation fails for any other reason we just start normally.
    let _handle = unsafe { CreateMutexW(None, false, &name) };
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return;
    }
    paths::init_log(paths);
    applog!("another instance is already running from {}; focusing it", paths.root.display());
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), &HSTRING::from(WINDOW_TITLE)) {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
    std::process::exit(0);
}

const WINDOW_TITLE: &str = "OfflineRetouch";

fn main() {
    let paths = paths::Paths::resolve();
    single_instance_or_exit(&paths);
    if let Err(e) = paths.ensure_dirs() {
        eprintln!("cannot create data folders under {}: {e}", paths.root.display());
    }
    paths::init_log(&paths);

    // Keep our own temp files on the drive, and fall back to a bundled WebView2 if needed.
    std::env::set_var("TEMP", &paths.tmp);
    std::env::set_var("TMP", &paths.tmp);
    // RETOUCH_WEBVIEW2=bundled forces the drive's copy even when WebView2 is installed (for testing).
    let force_bundled = std::env::var("RETOUCH_WEBVIEW2").map(|v| v == "bundled").unwrap_or(false);
    let bundled_ok = paths.webview2_runtime.join("msedgewebview2.exe").is_file();
    if bundled_ok && (force_bundled || !webview2_installed()) {
        grant_appcontainer_read(&paths.webview2_runtime);
        std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &paths.webview2_runtime);
        applog!("using bundled WebView2 runtime from {}", paths.webview2_runtime.display());
    } else if !webview2_installed() {
        applog!("WebView2 runtime not found and no bundled copy in {}", paths.webview2_runtime.display());
    }
    #[allow(unused_mut)]
    let mut webview_args = if std::env::var("RETOUCH_WEBVIEW_DEFAULT_ARGS").is_ok_and(|v| v == "1") {
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection".to_string()
    } else {
        WEBVIEW2_ARGS.to_string()
    };
    // E2E tests drive the UI over the Chrome DevTools Protocol. Debug builds only, so release builds
    // never open a debugging port.
    #[cfg(debug_assertions)]
    if let Ok(port) = std::env::var("RETOUCH_CDP_PORT") {
        if let Ok(port) = port.trim().parse::<u16>() {
            webview_args.push_str(&format!(" --remote-debugging-port={port}"));
            applog!("DevTools protocol enabled on 127.0.0.1:{port} (debug build)");
        }
    }

    let hw = hardware::Hardware::probe();
    let state = match state::AppState::new(paths.clone(), hw) {
        Ok(s) => s,
        Err(e) => {
            applog!("fatal: {e}");
            panic!("startup failed: {e}");
        }
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::save_settings,
            commands::engine_status,
            commands::list_models,
            commands::rescan_models,
            commands::set_active_model,
            image_cmds::generate_image,
            image_cmds::cancel_image,
            image_cmds::list_images,
            image_cmds::delete_image,
            image_cmds::load_image,
            image_cmds::image_estimate,
            commands::read_licenses,
            commands::open_folder,
        ])
        .setup(move |app| {
            let st = app.state::<state::AppState>();
            // Let the UI show uploaded and generated images straight from the drive. Only those two
            // folders: the rest of data\ (history.db, settings, logs, WebView2 profile) stays out of reach.
            let scope = app.asset_protocol_scope();
            let _ = scope.allow_directory(&st.paths.images, true);
            let _ = scope.allow_directory(&st.paths.uploads, true);
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title(WINDOW_TITLE)
                .inner_size(1280.0, 840.0)
                .min_inner_size(880.0, 600.0)
                // WebView2 profile (cache, local storage) lives on the drive, not in %LOCALAPPDATA%.
                .data_directory(st.paths.webview.clone())
                .additional_browser_args(&webview_args)
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build app")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                let st = app.state::<state::AppState>();
                tauri::async_runtime::block_on(st.shutdown());
            }
        });
}
