# Third-party notices

OfflineRetouch is built from the components below. Full license texts are in the `licenses` folder on the drive.

## Software

| Component | License | Use |
|---|---|---|
| [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) with [ggml](https://github.com/ggml-org/ggml) | MIT | Image editing and generation (`sd-server`) |
| [Tauri](https://tauri.app) | MIT / Apache-2.0 | Desktop app shell |
| [React](https://react.dev) | MIT | User interface |
| [Tailwind CSS](https://tailwindcss.com) | MIT | Styling |
| [SQLite](https://sqlite.org) (via rusqlite) | Public domain / MIT | Picture history |
| reqwest, tokio, serde, windows-rs and other Rust crates | MIT / Apache-2.0 | Backend |
| Microsoft Edge WebView2 Runtime, Fixed Version (only if bundled in `app\webview2`) | Microsoft Software License Terms (see below) | Fallback web runtime |
| NVIDIA CUDA runtime (only if the CUDA engine build is on the drive) | NVIDIA CUDA EULA, redistributable files | GPU acceleration |

### Microsoft Edge WebView2 Runtime (Fixed Version)

The app normally uses the WebView2 Runtime that is already part of Windows 10/11 and ships nothing from Microsoft.
A drive built with `build-drive.ps1 -WebView2` also carries the x64 Fixed Version runtime in `app\webview2`, for
the rare PC without WebView2. That copy is redistributed unmodified under the *Microsoft Software License Terms,
Microsoft Edge WebView2 Runtime* (<https://developer.microsoft.com/microsoft-edge/api/eula/webview2>, saved on the
drive as `licenses\Microsoft-Edge-WebView2-Runtime-LICENSE.txt`). The application adds significant primary
functionality, the runtime is downloaded only from Microsoft's own CDN, no Microsoft trademarks are used, and
SmartScreen plus all background networking are switched off, so no traffic or SmartScreen notice is expected.

## Models

| Model | License | Notes |
|---|---|---|
| Stable Diffusion v1.5 | CreativeML OpenRAIL-M | **Use restrictions apply** (Attachment A of the license). They are passed on to users through the first-run notice. |
| LCM-LoRA SD1.5 (latent-consistency) | OpenRAIL++ | Use restrictions apply |
| SDXS-512 (IDKiro) | OpenRAIL++ | Use restrictions apply |
| TAESD, TAEF2 (madebyollin) | MIT | Fast preview/decoder networks |
| FLUX.2 [klein] 4B (Black Forest Labs) | Apache-2.0 | The 9B variant is non-commercial and is **not** shipped |
| FLUX.2 VAE (Black Forest Labs) | Apache-2.0 | Repackaged by Comfy-Org |
| Qwen3-4B / Qwen3-4B-Instruct-2507 (text encoders) | Apache-2.0 | |
| Qwen-Image-Edit-2511 (Alibaba Qwen) | Apache-2.0 | GGUF by Unsloth; VAE repackaged by Comfy-Org |
| Qwen2.5-VL-7B-Instruct (text/vision encoder for Qwen-Image-Edit) | Apache-2.0 | GGUF by mradermacher |
| Z-Image-Turbo (Tongyi-MAI) + FLUX.1 VAE | Apache-2.0 | |

Deliberately excluded because of their licenses: FLUX.1-dev, FLUX.1 Kontext-dev, FLUX.2-dev, FLUX.2-klein-9B
(non-commercial); SD-Turbo, SDXL-Turbo, SD3.x (Stability AI community license).
