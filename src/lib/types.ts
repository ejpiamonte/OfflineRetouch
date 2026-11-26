// Mirrors the Rust types in src-tauri/src (serde field names).

export type Tier = "low" | "mid" | "high";
export type Backend = "cuda" | "vulkan" | "cpu";

export interface Gpu {
  name: string;
  vendor: string;
  vram_mb: number;
  shared_mb: number;
  integrated: boolean;
}

export interface Hardware {
  cpu_name: string;
  cores?: number;
  threads: number;
  avx2: boolean;
  avx512: boolean;
  ram_total_mb: number;
  /** RAM fitted in the PC (ram_total_mb is what Windows can use). */
  ram_installed_mb?: number;
  ram_available_mb: number;
  gpus: Gpu[];
  dgpu: Gpu | null;
  tier: Tier;
}

export interface Settings {
  accepted_notice: boolean;
  active_image: string | null;
  force_cpu: boolean;
}

export interface AppInfo {
  version: string;
  root: string;
  data_dir: string;
  uploads_dir: string;
  images_dir: string;
  hardware: Hardware;
  settings: Settings;
  budget_mb: number;
}

export interface ImageDefaults {
  width: number;
  height: number;
  steps: number;
  cfg: number;
  sampler?: string;
  sizes?: [number, number][];
  /** Settings this model only works with (e.g. ["steps", "cfg"] for 1-step models); the UI disables them. */
  locked?: string[];
  /** Retouch models: default for "how much to change". */
  strength?: number;
  /** Retouch models: default for "how much to change" when an area is painted. */
  mask_strength?: number;
  /** Longest side the model handles well when editing. */
  max_side?: number;
}

export type Fit = "good" | "slow" | "too_large";

/** "edit": follows plain instructions. "retouch": redraws the picture or a painted area. "txt2img": creates. */
export type Capability = "edit" | "retouch" | "txt2img" | string;

export interface ModelView {
  id: string;
  name: string;
  kind: "image";
  tier: Tier | null;
  description: string;
  license: string;
  license_url: string | null;
  capabilities: Capability[];
  min_ram_gb: number;
  defaults: ImageDefaults | null;
  files: Record<string, string>;
  user_added: boolean;
  untested?: boolean;
  installed: boolean;
  size_mb: number;
  fit: Fit;
  /** Recommended for editing on this PC. */
  recommended: boolean;
  /** Recommended for creating new pictures on this PC. */
  recommended_create: boolean;
  reason: string;
  est_memory_mb: number;
}

export interface ModelsResponse {
  models: ModelView[];
  active_edit: string | null;
  active_create: string | null;
}

export interface EngineInfo {
  state: "stopped" | "starting" | "ready" | "error" | "";
  model_id: string | null;
  backend: Backend | null;
  message: string | null;
}

export interface EngineStatus {
  image: EngineInfo;
}

export interface ImageRecord {
  id: string;
  file: string;
  prompt: string;
  negative: string | null;
  model_id: string | null;
  params: {
    width?: number;
    height?: number;
    steps?: number;
    cfg?: number;
    seed?: number;
    sampler?: string;
    model_name?: string;
    seconds?: number | null;
    /** Edits only. */
    mode?: "edit" | "retouch";
    /** Edits only: the picture that was edited (file in data\uploads). */
    source?: string | null;
    strength?: number;
    masked?: boolean;
  };
  created_at: number;
}

export interface ImageRequest {
  model_id: string | null;
  prompt: string;
  negative: string | null;
  width: number;
  height: number;
  steps: number;
  cfg: number;
  seed: number;
  mode: "edit" | "create";
  /** Edit: the picture as a data URL, scaled to width x height. */
  source?: string | null;
  /** Retouch: PNG data URL, white = repaint. */
  mask?: string | null;
  strength?: number | null;
}

/** Reply of `image_estimate`. */
export interface ImageEstimate {
  seconds: number | null;
  backend: Backend;
  on_gpu: boolean;
  /** true: learned from an earlier job on this PC; false: rough catalog figure. */
  measured: boolean;
}

export type ImageEvent =
  | { type: "status"; message: string }
  /** Job submitted. Sent again after an automatic GPU-to-CPU retry. */
  | { type: "started"; backend?: Backend; on_gpu?: boolean; seconds_estimate?: number | null }
  | {
      type: "progress";
      stage: string;
      completed: number | null;
      total: number | null;
      elapsed_ms: number;
      preview: string | null;
    }
  | { type: "done"; image: ImageRecord }
  | { type: "error"; message: string };

export interface LicenseFile {
  name: string;
  content: string;
}
