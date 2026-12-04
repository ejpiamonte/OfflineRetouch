# OfflineRetouch: Manual

This manual takes you from this GitHub repository to a working USB drive, and then through using it.
OfflineRetouch is an AI picture editor that runs entirely from a USB drive or external SSD on Windows 10/11:
give it a picture and say what to change ("make the background blue"), paint over an area to redo it, or create
new pictures. Once the drive is built it never needs the internet, an account or an install.

- **Already have a finished drive?** Skip to [Part 2: Use it](#part-2-use-it).
- **Want to build one?** Start with [Part 1](#part-1-build-a-drive). It takes about an hour, mostly downloading.

---

## What you need

### For the drive (every PC that uses it)

| | Minimum | Better |
|---|---|---|
| Windows | 10 or 11, 64-bit | |
| RAM | 8 GB | 16 GB, plus a graphics card with 6 GB+ for instruction edits |
| Drive | USB 3 stick, 8 GB free | USB 3 **SSD**: loads models about 10× faster |
| Drive format | **exFAT or NTFS** (FAT32 can't hold files over 4 GB) | |

Model packs:

| Pack | Size | Edit | Create | For PCs with |
|---|---|---|---|---|
| `low` | ~4 GB | SD 1.5 + LCM: paint over an area and repaint it | SD 1.5, SDXS-512 | 8 GB RAM |
| `mid` | +5 GB | FLUX.2 klein 4B: follows plain-word instructions | FLUX.2 klein 4B | 16 GB RAM, 4 GB+ graphics card |
| `high` | +28 GB | Qwen-Image-Edit 2511 (**not tested yet**) | Z-Image-Turbo | 32 GB+ RAM |

The app recommends the best model for each PC and each task by itself, so a drive with `low,mid` works everywhere.

### For building (one PC with internet, once)

1. **Node.js 20 or newer**: <https://nodejs.org> (LTS installer).
2. **Rust** (stable, MSVC): <https://rustup.rs>, accept the defaults.
3. **Visual Studio Build Tools** with the **Desktop development with C++** workload:
   <https://visualstudio.microsoft.com/visual-cpp-build-tools/>.
4. **Git**: <https://git-scm.com>.
5. About 5 GB of free space on the build PC for the Rust build, plus the drive's space.

---

## Part 1: Build a drive

Run these in **PowerShell**.

### 1. Get the code

```powershell
git clone https://github.com/ejpiamonte/OfflineRetouch.git
cd OfflineRetouch
npm install
```

### 2. Fix the build folder (important)

`src-tauri\.cargo\config.toml` sends Rust's build output to `E:\DevTools\targets\offline-retouch`, a folder that
only exists on the original developer's PC. On your PC, either **delete that file** (output then goes to
`src-tauri\target\`) or change the path to a folder with a few GB free.

### 3. Build the app

```powershell
npm run app:build
```

The result is one file: `src-tauri\target\release\offline-retouch.exe` (or `<your target-dir>\release\...`).

### 4. Build the drive

Plug in the drive (say it is `F:`) and run:

```powershell
.\tools\build-drive.ps1 -Drive F:\ -Packs low,mid -AppExe .\src-tauri\target\release\offline-retouch.exe
```

This downloads the stable-diffusion.cpp engine and the models (each file is checked against its SHA-256), copies
the app to `F:\OfflineRetouch.exe`, saves the licenses, and writes `READ ME FIRST.txt`.

| Option | When to use it |
|---|---|
| `-Packs low` / `low,mid` / `low,mid,high` | Which models to put on the drive. |
| `-Backends cpu,vulkan,cuda` | Add the NVIDIA CUDA engine. Default `cpu,vulkan` already works on NVIDIA, AMD and Intel cards. |
| `-WebView2` | Adds ~945 MB so the app also opens on the rare PC without Microsoft WebView2. |
| `-Verify` | Checks the models already on the drive against Hugging Face. Changes nothing. |
| `-SkipModels`, `-SkipEngines` | Re-run only part of the build (for example, just update the app). |

If a download fails, run the same command again: it only redoes what is missing.

Give it its own drive or its own folder (for example `F:\OfflineRetouch`). Putting it in the same folder as
[USB Uncensored AI](https://github.com/ejpiamonte/USB-Uncensored-AI) has not been tested: both apps keep their data in
`data\`.

### 5. Test it

Double-click **OfflineRetouch.exe** on the drive, drop in a picture and try an edit.

---

## Part 2: Use it

### Start

1. Plug the drive into a Windows 10/11 PC and double-click **OfflineRetouch.exe**.
2. If a blue box says **"Windows protected your PC"**, click **More info → Run anyway** (the app isn't code-signed
   yet).
3. If you copied the files from a downloaded .zip: right-click the exe **→ Properties → Unblock → OK**.
4. Accept the notice on the first start.

### Edit a picture

1. Drop a picture on the window, paste it (Ctrl+V) or click to choose one (PNG, JPEG, WebP).
2. Say what to change, then click **Apply edit**:

| Model | How to edit |
|---|---|
| **FLUX.2 klein**, **Qwen-Image-Edit** | Write the change in plain words: *"Change the background to solid blue"*, *"Remove the cup on the table"*. The rest of the picture is kept. |
| **Stable Diffusion 1.5** | **Paint over the area to change** with the brush, then describe what should be there. To change the background, paint the subject and turn on **Keep the painted area**. **How much to change** sets how far it moves from the original. |

3. Drag the slider on the result to compare before and after. **Keep editing this result** lets you make changes
   step by step. Every result is saved in **History**.

### Create a picture

Click **Create a picture**, describe it and click **Create**.

### How long it takes

| PC | Repaint (SD 1.5, 512 px) | Instruction edit (FLUX.2 klein, 512 px) |
|---|---|---|
| 8 GB RAM, no graphics card | 1–3 min | too large for 8 GB |
| 16 GB RAM, small graphics card (2–4 GB) | 15–60 s | 15–30 min |
| 16 GB RAM, graphics card with 6–8 GB | a few seconds | under a minute |
| 32 GB+ RAM, graphics card with 12 GB+ | a few seconds | seconds |

### Your data and privacy

- Your pictures, results, history and settings are saved only in the drive's `data` folder (`data\uploads`,
  `data\images`). Delete it to erase everything.
- The app makes no internet connections and installs nothing on the PC.
- Close the app and use Windows' **Safely remove** before unplugging.

### Troubleshooting

| Problem | Fix |
|---|---|
| "Failed to start", crash, or broken-looking results | Settings → **Use CPU only**, or pick a smaller model. |
| "Not enough memory" | Choose a smaller result size, close other programs, or use a lighter model. |
| An instruction edit takes very long | The graphics card is too small for that model. Use SD 1.5 with the brush instead. |
| Smart App Control blocks it (Windows 11) | There is no "Run anyway" for unsigned apps. Use another PC or turn Smart App Control off. |
| Blank white window / WebView2 message | Rebuild the drive with `-WebView2`. |
| Need logs | Settings → **Open logs** (`data\logs`). |

The full end-user guide is [docs/USER_GUIDE.md](docs/USER_GUIDE.md) (the drive's `READ ME FIRST.txt` is the same
text).

### Responsibility

The app adds no content filter. You are responsible for the pictures you edit, create and share, and you must
follow the law and each model's license ([docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md)). Only edit
pictures of real people with their consent.

---

## For developers

```powershell
Set-Content .env.local 'RETOUCH_ROOT=E:\OfflineRetouch-Drive'     # debug builds read the drive root from here
.\tools\build-drive.ps1 -Drive E:\OfflineRetouch-Drive -Packs low
npm run app:dev
```

Architecture, environment variables and the model tiers are in [README.md](README.md); the test checklist is in
[docs/TESTING.md](docs/TESTING.md).
