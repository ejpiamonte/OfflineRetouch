import { Channel, convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppInfo,
  EngineStatus,
  ImageEstimate,
  ImageEvent,
  ImageRecord,
  ImageRequest,
  LicenseFile,
  ModelsResponse,
  Settings,
} from "./types";

function channel<T>(cb: (e: T) => void): Channel<T> {
  const ch = new Channel<T>();
  ch.onmessage = cb;
  return ch;
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  engineStatus: () => invoke<EngineStatus>("engine_status"),

  listModels: () => invoke<ModelsResponse>("list_models"),
  rescanModels: () => invoke<ModelsResponse>("rescan_models"),
  setActiveModel: (id: string) => invoke<void>("set_active_model", { id }),

  generateImage: (req: ImageRequest, cb: (e: ImageEvent) => void) =>
    invoke<void>("generate_image", { req, onEvent: channel(cb) }),
  cancelImage: () => invoke<void>("cancel_image"),
  imageEstimate: (modelId: string | null, width: number, height: number, steps: number, edit: boolean) =>
    invoke<ImageEstimate>("image_estimate", { modelId, width, height, steps, edit }),
  listImages: () => invoke<ImageRecord[]>("list_images"),
  deleteImage: (id: string) => invoke<void>("delete_image", { id }),
  loadImage: (folder: "images" | "uploads", file: string) => invoke<string>("load_image", { folder, file }),

  readLicenses: () => invoke<LicenseFile[]>("read_licenses"),
  openFolder: (which: "data" | "models" | "logs" | "images") => invoke<void>("open_folder", { which }),
};

export const onEngineStatus = (cb: (s: EngineStatus) => void) =>
  listen<EngineStatus>("engine-status", (e) => cb(e.payload));

/** URL for a file stored on the drive (uploads, generated images). */
export const fileUrl = (dir: string, name: string) => convertFileSrc(`${dir}\\${name}`);

export const gb = (mb: number) => `${(mb / 1024).toFixed(mb >= 10240 ? 0 : 1)} GB`;

export function readFileAsDataUrl(file: Blob): Promise<string> {
  return new Promise<string>((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result));
    r.onerror = () => reject(r.error);
    r.readAsDataURL(file);
  });
}

export async function loadImageElement(src: string): Promise<HTMLImageElement> {
  const img = new Image();
  img.src = src;
  await img.decode();
  return img;
}

/**
 * Output size for editing a `w` x `h` picture: same shape, longest side `longest`, both sides a
 * multiple of 64 (what the image models need), never below 256.
 */
export function editSize(w: number, h: number, longest: number): [number, number] {
  const scale = longest / Math.max(w, h);
  const r = (v: number) => Math.max(256, Math.round((v * scale) / 64) * 64);
  return [r(w), r(h)];
}

/** The picture redrawn at exactly `w` x `h` as a PNG data URL (lossless, for the engine). */
export function scaledPng(img: HTMLImageElement, w: number, h: number): string {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d")!;
  g.imageSmoothingQuality = "high";
  g.drawImage(img, 0, 0, w, h);
  return c.toDataURL("image/png");
}

/**
 * Engine mask from the painted overlay: `w` x `h`, white where painted (= repaint), black elsewhere.
 * With `invert`, the painted area is kept and everything else is repainted.
 */
export function maskPng(painted: HTMLCanvasElement, w: number, h: number, invert: boolean): string {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const g = c.getContext("2d")!;
  // Painted strokes, recoloured white.
  g.drawImage(painted, 0, 0, w, h);
  g.globalCompositeOperation = "source-in";
  g.fillStyle = "#fff";
  g.fillRect(0, 0, w, h);
  // Black everywhere else.
  g.globalCompositeOperation = "destination-over";
  g.fillStyle = "#000";
  g.fillRect(0, 0, w, h);
  if (invert) {
    g.globalCompositeOperation = "difference";
    g.fillStyle = "#fff";
    g.fillRect(0, 0, w, h);
  }
  return c.toDataURL("image/png");
}

/** True if anything was painted on the overlay canvas. */
export function hasPaint(c: HTMLCanvasElement): boolean {
  const d = c.getContext("2d")!.getImageData(0, 0, c.width, c.height).data;
  for (let i = 3; i < d.length; i += 4) if (d[i] > 0) return true;
  return false;
}
