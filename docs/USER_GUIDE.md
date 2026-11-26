# OfflineRetouch: Quick Start

Edit and create pictures with AI, entirely from this drive. No internet, no account, nothing installed on the PC.

## Start it

1. Plug the drive into a Windows 10 or 11 PC.
2. Open the drive in File Explorer and double-click **OfflineRetouch.exe** (if your PC hides file extensions it is
   shown as just **OfflineRetouch**).
   - If a blue box says "Windows protected your PC", click **More info**, then **Run anyway**.
     This happens because the app is not code-signed. You may see it again on each new PC.
   - If the files came from a download (a .zip), Windows may block them. Right-click **OfflineRetouch.exe** →
     **Properties** → tick **Unblock** at the bottom → **OK**, then start it again.
3. The first time, read and accept the notice. The app picks the best models for this PC automatically.

Only one copy of the app runs at a time. Double-clicking it again brings the open window to the front.

## Edit a picture

1. Drop a picture on the window, paste it (Ctrl+V), or click to choose one (PNG, JPEG or WebP).
2. Say what to change, then click **Apply edit**. How you say it depends on the model:

| Model | How to edit |
|---|---|
| **FLUX.2 klein** and **Qwen-Image-Edit** (follow instructions) | Write the change in plain words: *"Change the background to solid blue"*, *"Remove the cup on the table"*, *"Make it a snowy winter day"*. The rest of the picture is kept. |
| **Stable Diffusion 1.5** (repaints) | **Paint over the area to change** with the brush, then describe what should be there (*"a clear blue sky"*). To change the **background**, paint the subject and turn on **Keep the painted area**. Without painting, the whole picture is redrawn; **How much to change** sets how far it moves from the original. |

3. Drag the slider on the result to compare **before** and **after**. **Keep editing this result** makes the result
   the next picture to edit, so you can make changes step by step.

Every result is kept in **History** below the picture. Click one to see it full size, compare it with the original,
edit it again or delete it.

## Create a picture

Click **Create a picture**, describe it and click **Create**.

## Speed

| PC | Repaint (SD 1.5, 512 px) | Instruction edit (FLUX.2 klein, 512 px) |
|---|---|---|
| 8 GB RAM, no graphics card | 1–3 min | too large for 8 GB |
| 16 GB RAM, small graphics card (2–4 GB) | 15–60 s | 15–30 min (runs on the processor) |
| 16 GB RAM, graphics card with 6–8 GB | a few seconds | well under a minute |
| 32 GB+ RAM, graphics card with 12 GB+ | a few seconds | seconds; Qwen-Image-Edit also available |

The first job after starting takes longer while the model loads from the drive. A USB 3 SSD loads models about
10× faster than a USB stick.

## Your data

- Pictures you edit, results, history and settings are saved only in the `data` folder on this drive
  (`data\images` holds results, `data\uploads` holds the pictures you edited). The app does not use the internet
  and does not install anything on the PC.
- To erase everything, delete the `data` folder.
- Before unplugging, close the app and use Windows' **Safely remove**.

## Troubleshooting

| Problem | Fix |
|---|---|
| "Failed to start", crash, or broken-looking results | Settings → **Use CPU only**. Or pick a smaller model. |
| "Not enough memory" | Choose a smaller result size, close other programs, or use a lighter model. |
| An instruction edit takes very long | The PC has no graphics card big enough for that model. Use Stable Diffusion 1.5 with the brush instead, or a PC with a 6 GB+ graphics card. |
| App won't open at all | The PC may block programs on USB drives (common on work PCs). Ask the PC's administrator. |
| "Smart App Control blocked an app" (Windows 11) | Smart App Control has no "Run anyway" button for unsigned apps. Use another PC, or turn Smart App Control off in Windows Security → App & browser control (on some Windows versions it can only be turned back on by resetting the PC). |
| Antivirus removed or blocked **OfflineRetouch.exe** | Restore it from the antivirus quarantine and allow it, or copy it from a backup of this drive. |
| Empty white window, or a message about "WebView2" | Windows is missing a component the app uses to draw its window. Drives with an `app\webview2` folder fix this on their own. |
| Logs for support | Settings → **Open logs** (`data\logs`). |

## Responsibility

The app adds no content filter. You are responsible for the pictures you edit, create and share, and you must
follow the law and each model's license (see Settings → Licenses). Only edit pictures of real people with their
consent.
