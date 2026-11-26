import { useEffect, useMemo, useState, type ReactNode } from "react";
import { api, fileUrl, gb } from "../lib/api";
import type { AppInfo, EngineStatus, ImageEstimate, ImageRecord, ModelsResponse } from "../lib/types";
import { roughTime, useImageJob } from "../lib/useImageJob";
import { Icon } from "./icons";
import { JobProgress } from "./ImageParts";
import { btnGhost, btnPrimary, EngineDot, engineLabel, FitBadge, input } from "./ui";

/** Settings to put back into the form ("Reuse settings" in the history). */
export interface CreateRequest {
  prompt: string;
  negative: string | null;
  seed: number | null;
  nonce: number;
}

interface Props {
  info: AppInfo;
  models: ModelsResponse;
  status: EngineStatus;
  busy: boolean;
  setBusy: (b: boolean) => void;
  onFinished: (r: ImageRecord | null) => void;
  /** Open a finished picture in the editor. */
  onEdit: (r: ImageRecord) => void;
  request: CreateRequest | null;
  history: ReactNode;
}

/** Index of the size with the fewest pixels. */
function smallestSize(sizes: [number, number][]): number {
  let best = 0;
  sizes.forEach(([w, h], i) => {
    if (w * h < sizes[best][0] * sizes[best][1]) best = i;
  });
  return best;
}

export function CreateView(p: Props) {
  const installed = p.models.models.filter((m) => m.installed && m.capabilities.includes("txt2img"));
  const [modelId, setModelId] = useState<string | null>(null);
  const model = installed.find((m) => m.id === (modelId ?? p.models.active_create)) ?? installed.find((m) => m.recommended_create) ?? installed[0];
  const d = model?.defaults;
  const sizes = useMemo<[number, number][]>(() => d?.sizes ?? [[d?.width ?? 512, d?.height ?? 512]], [d]);

  const [prompt, setPrompt] = useState("");
  const [negative, setNegative] = useState("");
  const [size, setSize] = useState(0);
  const [steps, setSteps] = useState(d?.steps ?? 4);
  const [cfg, setCfg] = useState(d?.cfg ?? 1);
  const [seed, setSeed] = useState(-1);
  const [advanced, setAdvanced] = useState(false);
  const [estimate, setEstimate] = useState<ImageEstimate | null>(null);
  const [estimateRound, setEstimateRound] = useState(0);
  const job = useImageJob(() => setEstimateRound((n) => n + 1), p.setBusy);
  const locked = new Set(d?.locked ?? []);
  const [selW, selH] = sizes[size] ?? sizes[0];

  useEffect(() => {
    if (!model) return;
    setSteps(model.defaults?.steps ?? 4);
    setCfg(model.defaults?.cfg ?? 1);
    setSize(model.fit === "slow" ? smallestSize(sizes) : 0);
  }, [model?.id, model?.fit]);

  useEffect(() => {
    if (!p.request) return;
    setPrompt(p.request.prompt);
    setNegative(p.request.negative ?? "");
    if (p.request.seed !== null) setSeed(p.request.seed);
  }, [p.request?.nonce]);

  useEffect(() => {
    if (!model) return;
    let live = true;
    const t = setTimeout(() => {
      api
        .imageEstimate(model.id, selW, selH, locked.has("steps") ? (d?.steps ?? steps) : steps, false)
        .then((e) => live && setEstimate(e))
        .catch(() => live && setEstimate(null));
    }, 400);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [model?.id, selW, selH, steps, estimateRound]);

  const generate = async () => {
    if (!model || !prompt.trim() || p.busy) return;
    const rec = await job.run({
      mode: "create",
      model_id: model.id,
      prompt: prompt.trim(),
      negative: negative.trim() || null,
      width: selW,
      height: selH,
      steps: locked.has("steps") ? (d?.steps ?? steps) : steps,
      cfg: locked.has("cfg") ? (d?.cfg ?? cfg) : cfg,
      seed,
    });
    p.onFinished(rec);
  };

  const estSeconds = estimate?.seconds ?? null;
  const estText =
    estSeconds == null ? null : `${roughTime(estSeconds).replace(/^a/, "A")} per picture ${estimate?.on_gpu ? "on the graphics card" : "on the processor"}${estimate?.measured ? "" : " (rough estimate)"}`;

  return (
    <div className="flex h-full min-w-0">
      <div className="w-[360px] shrink-0 border-r border-white/5 overflow-y-auto p-5 space-y-4">
        <div>
          <h1 className="text-lg font-semibold">Create a picture</h1>
          <div className="flex items-center gap-2 text-xs text-muted mt-1" title={p.status.image.message ?? ""}>
            <EngineDot info={p.status.image} /> {engineLabel(p.status.image)}
          </div>
        </div>

        {installed.length === 0 ? (
          <div className="rounded-xl border border-line p-4 text-sm text-muted">No model on this drive can create new pictures.</div>
        ) : (
          <>
            <label className="block">
              <span className="text-xs text-muted">Model</span>
              <select className={input + " mt-1"} value={model?.id} disabled={job.running} onChange={(e) => setModelId(e.target.value)}>
                {installed.map((m) => (
                  <option key={m.id} value={m.id} disabled={m.fit === "too_large"}>
                    {m.name} {m.recommended_create ? "(recommended)" : m.fit === "slow" ? "(slow on this PC)" : m.fit === "too_large" ? "(too large)" : ""}
                  </option>
                ))}
              </select>
              {model && (
                <div className="mt-1.5 flex items-center gap-2 text-xs text-muted">
                  <FitBadge m={model} task="create" /> {gb(model.size_mb)}
                </div>
              )}
            </label>

            <label className="block">
              <span className="text-xs text-muted">Describe the picture</span>
              <textarea
                className={input + " mt-1 h-32 resize-none"}
                placeholder="A cozy cabin in a snowy forest at dusk, warm light in the windows, photorealistic"
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) generate();
                }}
              />
            </label>

            <label className="block">
              <span className="text-xs text-muted">Size</span>
              <div className="mt-1 flex flex-wrap gap-1.5">
                {sizes.map(([w, h], i) => (
                  <button
                    key={`${w}x${h}`}
                    disabled={job.running}
                    onClick={() => setSize(i)}
                    aria-pressed={i === size}
                    className={`px-2.5 py-1 rounded-lg text-xs border ${i === size ? "border-white/60 bg-white/10" : "border-line hover:bg-white/5"}`}
                  >
                    {w}×{h}
                  </button>
                ))}
              </div>
            </label>

            <button className="text-xs text-muted hover:text-white flex items-center gap-1 rounded" onClick={() => setAdvanced((a) => !a)} aria-expanded={advanced}>
              <Icon name="down" size={14} className={advanced ? "rotate-180" : ""} /> Advanced
            </button>
            {advanced && (
              <div className="space-y-3">
                <label className="block">
                  <span className="text-xs text-muted">Avoid (negative prompt)</span>
                  <input className={input + " mt-1"} value={negative} onChange={(e) => setNegative(e.target.value)} placeholder="blurry, low quality" />
                </label>
                <label className="block">
                  <span className="text-xs text-muted">
                    Steps: {steps}
                    {locked.has("steps") && " (fixed for this model)"}
                  </span>
                  <input type="range" min={1} max={40} value={steps} disabled={locked.has("steps")} onChange={(e) => setSteps(+e.target.value)} className="w-full disabled:opacity-40" />
                </label>
                <label className="block">
                  <span className="text-xs text-muted">
                    Guidance (CFG): {cfg.toFixed(1)}
                    {locked.has("cfg") && " (fixed for this model)"}
                  </span>
                  <input type="range" min={1} max={12} step={0.5} value={cfg} disabled={locked.has("cfg")} onChange={(e) => setCfg(+e.target.value)} className="w-full disabled:opacity-40" />
                </label>
                <label className="block">
                  <span className="text-xs text-muted">Seed (-1 = random)</span>
                  <div className="flex gap-2 mt-1">
                    <input type="number" className={input} value={seed} onChange={(e) => setSeed(parseInt(e.target.value || "-1", 10))} />
                    <button className={btnGhost} onClick={() => setSeed(-1)} title="Random" aria-label="Use a random seed">
                      <Icon name="dice" />
                    </button>
                  </div>
                </label>
              </div>
            )}

            {model?.fit === "slow" && (
              <div role="note" className="rounded-lg border border-amber-400/30 bg-amber-400/10 p-3 text-xs leading-relaxed text-amber-100">
                <div className="mb-0.5 text-[13px] font-semibold text-amber-200">This model is slow on this PC</div>
                {model.reason}
              </div>
            )}
            {estText && !job.running && <div className={`text-xs ${estSeconds! > 60 ? "text-amber-200/90" : "text-muted"}`}>{estText}.</div>}

            {job.running ? (
              <button className={btnGhost + " w-full justify-center"} onClick={job.cancel}>
                <Icon name="stop" size={14} /> Cancel
              </button>
            ) : (
              <button className={btnPrimary + " w-full justify-center"} disabled={!prompt.trim() || p.busy} onClick={generate} title="Create (Ctrl+Enter)" aria-keyshortcuts="Control+Enter">
                <Icon name="sparkle" size={16} /> Create
              </button>
            )}
          </>
        )}
      </div>

      <div className="flex-1 min-w-0 overflow-y-auto p-6">
        <div className="rounded-2xl border border-line bg-black/20 min-h-[380px] grid place-items-center p-4">
          {job.running ? (
            <JobProgress job={job} shape={[selW, selH]} />
          ) : job.result ? (
            <div className="text-center space-y-3">
              <img src={fileUrl(p.info.images_dir, job.result.file)} alt={job.result.prompt} className="max-h-[560px] rounded-xl mx-auto" />
              <button className={btnGhost} onClick={() => p.onEdit(job.result!)}>
                <Icon name="edit" size={16} /> Edit this picture
              </button>
            </div>
          ) : job.error ? (
            <div className="text-sm text-red-300 whitespace-pre-wrap max-w-lg selectable">{job.error}</div>
          ) : (
            <div className="text-muted text-sm flex flex-col items-center gap-2">
              <Icon name="image" size={40} />
              Your picture will appear here.
            </div>
          )}
        </div>
        {p.history}
      </div>
    </div>
  );
}
