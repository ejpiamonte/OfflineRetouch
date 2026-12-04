# OfflineRetouch

A portable, fully offline AI picture editor for Windows 10/11 that runs from a USB drive or external SSD.
Give it a picture and say what to change ("make the background blue"), or paint over an area to redo it. It can
also create new pictures. No internet, no installs, no accounts, and no content filter added by the app.

**New here? Read [MANUAL.md](MANUAL.md)**: what you need, how to build a drive, and how to use it.

```
OfflineRetouch.exe  (Tauri 2: Rust core + React UI in WebView2)
 ├─ HardwareProbe → Recommender (per task: edit / create)
 └─ stable-diffusion.cpp sd-server (127.0.0.1, random port, Job Object)
     ├─ instruction edit: picture sent as a reference image (ref_images)  FLUX.2 klein, Qwen-Image-Edit
     ├─ retouch: img2img (init_image + strength), optional painted mask   SD 1.5 + LCM
     └─ create: txt2img                                                   SD 1.5, SDXS, FLUX.2 klein, Z-Image
```

All writes go to `<drive>\data` (SQLite history, settings, results in `images`, edited pictures in `uploads`,
WebView2 profile, logs, temp).

It is a sibling of USB Uncensored AI (chat assistant) and shares its portability layer: drive-root detection,
offline WebView2 flags, single-instance mutex, Job Object, GPU→CPU fallback and the drive builder.

## Model tiers

| Tier (installed RAM) | Edit | Create | Pack size |
|---|---|---|---|
| Low (8 GB) | SD 1.5 + LCM: retouch, paint-over-area | SD 1.5, SDXS-512 | ~4 GB |
| Mid (16 GB) | FLUX.2 klein 4B: follows plain instructions | FLUX.2 klein 4B | +5 GB |
| High (32 GB+) | Qwen-Image-Edit 2511 (**untested**, see below) | Z-Image-Turbo | +28 GB |

The recommender picks per task. A model is only recommended if it is fast enough on this PC: FLUX.2 klein needs a
graphics card with 4 GB+ VRAM, so on a 16 GB PC with a 2 GB card the editor defaults to SD 1.5 and explains that
FLUX.2 klein can follow instructions but takes 15–30 minutes there.

Measured on the dev box (Ryzen 5 2400G, 16 GB, RX 460 2 GB), 512×512:

| Job | Time | Quality |
|---|---|---|
| SD 1.5 retouch with painted mask, GPU (Vulkan) | 35 s in the app (incl. engine start) | Masked area replaced, rest untouched |
| FLUX.2 klein "change the background to solid blue", CPU (sd-cli) | 1086 s (sampling 936 s + VAE 102 s) | Excellent: subject kept exactly, background replaced |

Qwen-Image-Edit 2511 is in the catalog with the files and flags from sd.cpp's `docs/models/qwen_image_edit.md`
(`qwen_image_zero_cond_t=true`, cfg 2.5, flow-shift 3). It uses the GGUF Qwen2.5-VL-7B encoder + mmproj pairing,
which the guide shows for 2509 but not 2511. It has never been run: it needs a 32 GB+ PC.

## Repository layout

| Path | What |
|---|---|
| `src-tauri/src/` | Rust core: `hardware.rs`, `registry.rs` (catalog), `recommend.rs` (fit + per-task picks), `state.rs` (engine lifecycle), `engines/` (sd-server, Job Object), `image_cmds.rs` (edit/create jobs, estimates), `store.rs` (SQLite), `commands.rs` (IPC) |
| `src/` | React UI: `EditView` (drop/paste, brush mask, before/after), `CreateView`, history, models, settings, first-run notice |
| `tools/catalog.source.json` | Model catalog: tiers, capabilities (`edit`, `retouch`, `txt2img`), files, sources, licenses |
| `tools/engines.lock.json` | Pinned sd.cpp build |
| `tools/build-drive.ps1` | Assembles a drive: engine, models (SHA-256 verified), licenses, app, READ ME |
| `tests/e2e/edit-test.mjs` | End-to-end test of the editor over CDP |
| `docs/` | User guide (also `READ ME FIRST.txt` on the drive), testing notes, third-party notices |

## Develop

Requirements (dev machine only): Node 20+, Rust (stable, MSVC), VS Build Tools C++ workload.

```powershell
npm install
Set-Content .env.local 'RETOUCH_ROOT=E:\OfflineRetouch-Drive'          # debug builds read the drive root from here
.\tools\build-drive.ps1 -Drive E:\OfflineRetouch-Drive -Packs low       # engine + low-tier models
npx tauri build --debug --no-bundle                                     # or: npm run app:dev
```

`src-tauri/.cargo/config.toml` puts Rust build output on `E:` (the dev box has a full C: drive); change it elsewhere.

| Environment variable | Effect |
|---|---|
| `RETOUCH_ROOT=<folder>` | Drive root override (default: the folder containing the exe). |
| `RETOUCH_CDP_PORT=<port>` | Debug builds only: WebView2 remote debugging for the E2E test. |
| `RETOUCH_WEBVIEW2=bundled` | Use `<drive>\app\webview2` even when WebView2 is installed. |
| `RETOUCH_WEBVIEW_DEFAULT_ARGS=1` | Use wry's default WebView2 arguments instead of the offline flags. |

## Build a drive

```powershell
npm run app:build                                   # → <target-dir>\release\offline-retouch.exe
.\tools\build-drive.ps1 -Drive F:\ -Packs low,mid -AppExe E:\DevTools\targets\offline-retouch\release\offline-retouch.exe
```

Options: `-Packs low,mid,high` / `@()`, `-AppExe`, `-SkipEngines`, `-SkipModels`, `-SkipLicenses`, `-SkipHashCheck`,
`-KeepCache`, `-WebView2` / `-WebView2Cab <file>` (fixed WebView2 runtime for PCs without it, ~945 MB), `-Verify`
(re-hash model files against Hugging Face), `-Backends cpu,vulkan,cuda`. The drive must be exFAT or NTFS.
Every run writes `READ ME FIRST.txt` and regenerates `models\catalog.json`.

The exe is **not code-signed**: SmartScreen shows "Windows protected your PC" on each new PC (More info → Run anyway),
and Windows 11 Smart App Control blocks it. Signing is the only real fix.

## Portability and offline behaviour

The shell code is shared with USB Uncensored AI, where it was measured on 2026-11-26: all writes stay under
`<drive>\data`, WebView2 runs with background networking, component updates, SmartScreen and DNS (except localhost)
switched off, so there were 0 non-loopback connections, and a hard kill leaves no engine processes. For
OfflineRetouch, the Job Object cleanup is re-checked by the E2E test; the network and file-system audit has not been
repeated yet.

## Licensing

Only models whose licenses allow redistribution are in the catalog. See [docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md).
