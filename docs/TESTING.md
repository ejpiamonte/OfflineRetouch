# Testing checklist

Run this before every release and whenever `tools/engines.lock.json` or the catalog changes.

## Matrix

Windows 10 22H2 and Windows 11 × {8 GB, 16 GB, 32 GB} × {no dGPU / Intel iGPU, AMD, NVIDIA},
from a USB 3 SSD **and** a USB 2 flash stick.

## Per machine

1. **Offline:** disable all network adapters *before* plugging in the drive. Everything below must work.
2. **First run:** notice appears; Models page shows the right hardware and tier; the recommended editing model
   matches the PC (SD 1.5 without a 4 GB+ graphics card, FLUX.2 klein with one, Qwen-Image-Edit on 32 GB+ with a
   big card).
3. **Open a picture:** by drag-and-drop, Ctrl+V and the file picker (PNG, JPEG, WebP; also a large photo, e.g. 4000 px).
4. **Instruction edit** (FLUX.2 klein / Qwen-Image-Edit): "Change the background to solid blue". The subject stays
   the same. Record seconds.
5. **Retouch with brush** (SD 1.5): paint an area, describe it, apply. Only the painted area changes.
   With **Keep the painted area** on, everything except the painted area changes.
6. **Retouch without brush:** at 30% the result stays close to the original; at 90% it is mostly new.
7. **Before/after, Keep editing, History:** compare slider works; "Keep editing this result" loads the result;
   history item opens, "Edit this picture" and "Reuse settings" work; Delete removes the result (and the edited
   picture in `data\uploads` once no other result uses it).
8. **Create:** a new picture with the recommended create model.
9. **Cancel:** cancel a slow job midway. The app is ready again within a few seconds.
10. **Use CPU only:** turn on, edit, turn off.
11. **Resilience:** kill `sd-server.exe` in Task Manager mid-job: an error appears and the next job works.
    Kill `OfflineRetouch.exe`: no `sd-server` processes remain (Job Object).
12. **Unplug test:** edit, close the app, unplug, replug. History is intact.
13. **No trace:** Process Monitor filtered to `OfflineRetouch.exe`, `msedgewebview2.exe`, `sd-server.exe`: no writes
    outside the drive (exceptions: Windows prefetch, pagefile and GPU driver shader caches).

## Automated end-to-end test

`tests/e2e/edit-test.mjs` drives the real app (debug exe with the frontend embedded) through the Chrome DevTools
Protocol of its WebView2 window. Node 22+, no npm packages. It covers checklist items 2, 3 (file picker), 5, 7
(before/after, history record, Keep editing, re-opening the same file) and 11 (Job Object), and with
`--instruct` item 4. It always starts from the recommended model, because the app remembers the last model used.

```bash
npx tauri build --debug --no-bundle                     # self-contained debug exe
node tests/e2e/edit-test.mjs                            # retouch path (~1 min)
node tests/e2e/edit-test.mjs --instruct                 # + FLUX.2 klein instruction edit (~20 min on a CPU)
node tests/e2e/edit-test.mjs --root F:\ --image C:\pics\photo.png
```

Screenshots go to `<root>\_qa\edit`.

## Results

| Date | PC | Result |
|---|---|---|
| 2026-11-26 | Ryzen 5 2400G, 16 GB, RX 460 2 GB, Win 10 22H2 | `edit-test.mjs --instruct`: 8/8. SD 1.5 masked retouch on Vulkan 27-35 s incl. engine start; FLUX.2 klein "change the background to solid blue" on CPU 1001 s, subject kept, background replaced; Job Object cleanup 0.26 s. Found and fixed: choosing the same file again did nothing (now a test step); 60% strength barely changed a painted area (painted areas now default to 90%). |

Unit tests: `cargo test` in `src-tauri` (recommender per hardware profile, error mapping, history cleanup).
