import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, editSize, fileUrl, gb, hasPaint, loadImageElement, maskPng, readFileAsDataUrl, scaledPng } from "../lib/api";
import type { AppInfo, EngineStatus, ImageEstimate, ImageRecord, ModelsResponse, ModelView } from "../lib/types";
import { roughTime, useImageJob } from "../lib/useImageJob";
import { Icon } from "./icons";
import { BeforeAfter, JobProgress } from "./ImageParts";
import { btnGhost, btnPrimary, EngineDot, engineLabel, FitBadge, input, Toggle } from "./ui";

/** What the app asks the editor to load: a stored picture, optionally with the instruction that made it. */
export interface EditRequest {
  folder: "images" | "uploads";
  file: string;
  prompt?: string;
  nonce: number;
}

interface Source {
  url: string;
  img: HTMLImageElement;
  w: number;
  h: number;
}

interface Props {
  visible: boolean;
  info: AppInfo;
  models: ModelsResponse;
  status: EngineStatus;
  busy: boolean;
  setBusy: (b: boolean) => void;
  onFinished: (r: ImageRecord | null) => void;
  request: EditRequest | null;
  history: ReactNode;
}

/** Longest-side choices for the result. */
const SIDES = [512, 768, 1024];
/** Internal resolution of the paint overlay (longest side). */
const MASK_PX = 1024;

const isInstruct = (m?: ModelView) => !!m?.capabilities.includes("edit");

export function EditView(p: Props) {
  const editModels = p.models.models.filter((m) => m.capabilities.includes("edit") || m.capabilities.includes("retouch"));
  const installed = editModels.filter((m) => m.installed);
  const [modelId, setModelId] = useState<string | null>(null);
  const model = installed.find((m) => m.id === (modelId ?? p.models.active_edit)) ?? installed.find((m) => m.recommended) ?? installed[0];
  const d = model?.defaults;
  const instruct = isInstruct(model);
  const retouch = !instruct && !!model;
  const maxSide = d?.max_side ?? Math.max(d?.width ?? 512, d?.height ?? 512);
  const sides = useMemo(() => SIDES.filter((s) => s <= maxSide), [maxSide]);

  const [src, setSrc] = useState<Source | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [prompt, setPrompt] = useState("");
  const [negative, setNegative] = useState("");
  const [side, setSide] = useState(512);
  const [strength, setStrength] = useState(0.6);
  /** The user moved the strength slider; until then it follows the painted/unpainted default. */
  const [strengthTouched, setStrengthTouched] = useState(false);
  const [steps, setSteps] = useState(d?.steps ?? 4);
  const [cfg, setCfg] = useState(d?.cfg ?? 1);
  const [seed, setSeed] = useState(-1);
  const [advanced, setAdvanced] = useState(false);
  const [estimate, setEstimate] = useState<ImageEstimate | null>(null);
  const [estimateRound, setEstimateRound] = useState(0);
  const [dragOver, setDragOver] = useState(false);
  /** Shown instead of the editor after a job, until the user goes back to editing. */
  const [showResult, setShowResult] = useState(false);
  /** The picture (data URL) the shown result was made from, for before/after. */
  const [resultBefore, setResultBefore] = useState<string | null>(null);

  // Paint overlay (retouch models).
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [brush, setBrush] = useState(48);
  const [erase, setErase] = useState(false);
  const [invert, setInvert] = useState(false);
  const [painted, setPainted] = useState(false);
  const drawing = useRef<{ x: number; y: number } | null>(null);

  // Default strength: a painted area is meant to be replaced (at 60% SD 1.5 keeps most of what was there),
  // while redrawing the whole picture should stay closer to it.
  useEffect(() => {
    if (!strengthTouched) setStrength(painted ? (d?.mask_strength ?? 0.9) : (d?.strength ?? 0.6));
  }, [painted, strengthTouched, model?.id]);

  const job = useImageJob(() => setEstimateRound((n) => n + 1), p.setBusy);
  const fileInput = useRef<HTMLInputElement>(null);

  // Model defaults when switching models. A model that is slow on this PC starts at the smallest size.
  useEffect(() => {
    if (!model) return;
    setSteps(model.defaults?.steps ?? 4);
    setCfg(model.defaults?.cfg ?? 1);
    setStrengthTouched(false);
    const preferred = model.fit === "slow" ? sides[0] : Math.min(maxSide, model.defaults?.width ?? 512);
    setSide(sides.includes(preferred) ? preferred : sides[0] ?? 512);
  }, [model?.id, model?.fit]);

  const setSource = useCallback(async (url: string) => {
    try {
      const img = await loadImageElement(url);
      setSrc({ url, img, w: img.naturalWidth, h: img.naturalHeight });
      setLoadError(null);
      setShowResult(false);
      job.setError(null);
    } catch {
      setLoadError("That file isn't a picture this app can open. Use PNG, JPEG or WebP.");
    }
  }, []);

  const openFile = async (f: File | null | undefined) => {
    if (!f) return;
    if (!/^image\/(png|jpeg|webp|bmp|gif)$/.test(f.type)) {
      setLoadError("Please choose a PNG, JPEG or WebP picture.");
      return;
    }
    await setSource(await readFileAsDataUrl(f));
  };

  // Load a picture the app asks for (e.g. "Edit this picture" in the history).
  useEffect(() => {
    if (!p.request) return;
    api
      .loadImage(p.request.folder, p.request.file)
      .then((url) => setSource(url))
      .catch((e) => setLoadError(String(e)));
    if (p.request.prompt !== undefined) setPrompt(p.request.prompt);
  }, [p.request?.nonce]);

  // Ctrl+V pastes a picture while this view is open.
  useEffect(() => {
    if (!p.visible) return;
    const onPaste = (e: ClipboardEvent) => {
      const item = [...(e.clipboardData?.items ?? [])].find((i) => i.type.startsWith("image/"));
      if (item && !job.running) {
        e.preventDefault();
        openFile(item.getAsFile());
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [p.visible, job.running]);

  // New picture: fresh, empty overlay at the picture's shape.
  useEffect(() => {
    const c = canvasRef.current;
    if (!c || !src) return;
    const k = MASK_PX / Math.max(src.w, src.h);
    c.width = Math.round(src.w * Math.min(1, k));
    c.height = Math.round(src.h * Math.min(1, k));
    setPainted(false);
  }, [src, retouch, showResult]);

  const [tw, th] = src ? editSize(src.w, src.h, side) : [side, side];

  // Expected time for the current choice (debounced).
  useEffect(() => {
    if (!model) return;
    let live = true;
    const t = setTimeout(() => {
      api
        .imageEstimate(model.id, tw, th, steps, true)
        .then((e) => live && setEstimate(e))
        .catch(() => live && setEstimate(null));
    }, 400);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [model?.id, tw, th, steps, estimateRound]);

  // ---- painting
  const point = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const c = e.currentTarget;
    const r = c.getBoundingClientRect();
    return { x: ((e.clientX - r.left) / r.width) * c.width, y: ((e.clientY - r.top) / r.height) * c.height, scale: c.width / r.width };
  };
  const stroke = (from: { x: number; y: number }, to: { x: number; y: number }, scale: number) => {
    const g = canvasRef.current!.getContext("2d")!;
    g.globalCompositeOperation = erase ? "destination-out" : "source-over";
    g.strokeStyle = "rgb(255, 64, 96)";
    g.lineWidth = brush * scale;
    g.lineCap = "round";
    g.lineJoin = "round";
    g.beginPath();
    g.moveTo(from.x, from.y);
    g.lineTo(to.x, to.y);
    g.stroke();
  };
  const clearPaint = () => {
    const c = canvasRef.current;
    c?.getContext("2d")!.clearRect(0, 0, c.width, c.height);
    setPainted(false);
  };

  // ---- run
  const locked = new Set(d?.locked ?? []);
  const ready = !!model && !!src && !!prompt.trim() && !p.busy;
  const apply = async () => {
    if (!ready || !model || !src) return;
    const source = scaledPng(src.img, tw, th);
    const c = canvasRef.current;
    const mask = retouch && c && painted ? maskPng(c, tw, th, invert) : null;
    setResultBefore(source);
    setShowResult(true);
    const rec = await job.run({
      mode: "edit",
      model_id: model.id,
      prompt: prompt.trim(),
      negative: negative.trim() || null,
      width: tw,
      height: th,
      steps: locked.has("steps") ? (d?.steps ?? steps) : steps,
      cfg: locked.has("cfg") ? (d?.cfg ?? cfg) : cfg,
      seed,
      source,
      mask,
      strength: retouch ? strength : null,
    });
    p.onFinished(rec);
    if (!rec) setShowResult(false);
  };

  const keepEditing = async () => {
    if (!job.result) return;
    await setSource(await api.loadImage("images", job.result.file));
  };

  const estSeconds = estimate?.seconds ?? null;
  const estText =
    estSeconds == null ? null : `${roughTime(estSeconds).replace(/^a/, "A")} per edit ${estimate?.on_gpu ? "on the graphics card" : "on the processor"}${estimate?.measured ? "" : " (rough estimate)"}`;

  // ---------------------------------------------------------------- layout
  return (
    <div className="flex h-full min-w-0">
      {/* Controls */}
      <div className="w-[360px] shrink-0 border-r border-white/5 overflow-y-auto p-5 space-y-4">
        <div>
          <h1 className="text-lg font-semibold">Edit a picture</h1>
          <div className="flex items-center gap-2 text-xs text-muted mt-1" title={p.status.image.message ?? ""}>
            <EngineDot info={p.status.image} /> {engineLabel(p.status.image)}
          </div>
        </div>

        {installed.length === 0 ? (
          <div className="rounded-xl border border-line p-4 text-sm text-muted">
            No editing model is installed on this drive. Rebuild the drive with a model pack (see READ ME FIRST.txt).
          </div>
        ) : (
          <>
            <label className="block">
              <span className="text-xs text-muted">Model</span>
              <select className={input + " mt-1"} value={model?.id} disabled={job.running} onChange={(e) => setModelId(e.target.value)}>
                {installed.map((m) => (
                  <option key={m.id} value={m.id} disabled={m.fit === "too_large"}>
                    {m.name} {m.recommended ? "(recommended)" : m.fit === "slow" ? "(slow on this PC)" : m.fit === "too_large" ? "(too large)" : ""}
                  </option>
                ))}
              </select>
              {model && (
                <div className="mt-1.5 flex flex-wrap items-center gap-2 text-xs text-muted">
                  <FitBadge m={model} task="edit" /> {gb(model.size_mb)} · {instruct ? "follows instructions" : "repaints"}
                </div>
              )}
            </label>

            <label className="block">
              <span className="text-xs text-muted">{instruct ? "What should change?" : "What should the changed area show?"}</span>
              <textarea
                className={input + " mt-1 h-28 resize-none"}
                placeholder={instruct ? "Make the background solid blue. Keep everything else the same." : "a clear blue sky"}
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) apply();
                }}
              />
            </label>

            <div className="rounded-lg bg-white/5 p-3 text-xs leading-relaxed text-neutral-300">
              {instruct ? (
                <>
                  Write the change in plain words, for example <i>"remove the cup on the table"</i>, <i>"make it a snowy winter day"</i> or{" "}
                  <i>"turn it into a pencil sketch"</i>. The rest of the picture is kept.
                </>
              ) : (
                <>
                  <b>Paint over the area to change</b> on the picture, then describe what should be there. Without painting, the whole picture is
                  redrawn. To change a <b>background</b>: paint the subject and turn on <i>Keep the painted area</i>.
                </>
              )}
            </div>

            {retouch && (
              <div className="space-y-3">
                <div className="flex items-center gap-2">
                  <button className={`${btnGhost} ${!erase ? "ring-1 ring-white/40" : ""}`} onClick={() => setErase(false)} aria-pressed={!erase}>
                    <Icon name="brush" size={16} /> Paint
                  </button>
                  <button className={`${btnGhost} ${erase ? "ring-1 ring-white/40" : ""}`} onClick={() => setErase(true)} aria-pressed={erase}>
                    <Icon name="eraser" size={16} /> Erase
                  </button>
                  <button className={btnGhost} onClick={clearPaint} disabled={!painted}>
                    Clear
                  </button>
                </div>
                <label className="block">
                  <span className="text-xs text-muted">Brush size: {brush}px</span>
                  <input type="range" min={8} max={160} value={brush} onChange={(e) => setBrush(+e.target.value)} className="w-full" />
                </label>
                <div className="flex items-center justify-between">
                  <div>
                    <div className="text-sm">Keep the painted area</div>
                    <div className="text-xs text-muted">Change everything except what you painted.</div>
                  </div>
                  <Toggle checked={invert} onChange={setInvert} label="Keep the painted area" />
                </div>
                <label className="block">
                  <span className="text-xs text-muted">How much to change: {Math.round(strength * 100)}%</span>
                  <input type="range" min={0.1} max={1} step={0.05} value={strength} onChange={(e) => {
                      setStrength(+e.target.value);
                      setStrengthTouched(true);
                    }} className="w-full" />
                  <div className="flex justify-between text-[11px] text-muted">
                    <span>subtle</span>
                    <span>completely new</span>
                  </div>
                </label>
              </div>
            )}

            {src && (
              <label className="block">
                <span className="text-xs text-muted">Result size</span>
                <div className="mt-1 flex flex-wrap gap-1.5">
                  {sides.map((s) => {
                    const [w, h] = editSize(src.w, src.h, s);
                    return (
                      <button
                        key={s}
                        disabled={job.running}
                        onClick={() => setSide(s)}
                        aria-pressed={s === side}
                        className={`px-2.5 py-1 rounded-lg text-xs border ${s === side ? "border-white/60 bg-white/10" : "border-line hover:bg-white/5"}`}
                      >
                        {w}×{h}
                      </button>
                    );
                  })}
                </div>
              </label>
            )}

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
                  <span className="text-xs text-muted">Guidance (CFG): {cfg.toFixed(1)}</span>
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
            {model?.untested && (
              <div className="rounded-lg border border-sky-400/30 bg-sky-400/10 p-3 text-xs text-sky-100">
                This model hasn't been tested on real hardware yet. If it fails, pick another model.
              </div>
            )}
            {estText && !job.running && src && <div className={`text-xs ${estSeconds! > 60 ? "text-amber-200/90" : "text-muted"}`}>{estText}.</div>}

            {job.running ? (
              <button className={btnGhost + " w-full justify-center"} onClick={job.cancel}>
                <Icon name="stop" size={14} /> Cancel
              </button>
            ) : (
              <button className={btnPrimary + " w-full justify-center"} disabled={!ready} onClick={apply} title="Apply (Ctrl+Enter)" aria-keyshortcuts="Control+Enter">
                <Icon name="sparkle" size={16} /> {src ? "Apply edit" : "Add a picture first"}
              </button>
            )}
          </>
        )}
      </div>

      {/* Picture */}
      <div
        className="flex-1 min-w-0 overflow-y-auto p-6"
        onDragOver={(e) => {
          if (job.running) return;
          e.preventDefault();
          setDragOver(true);
        }}
        onDragLeave={() => setDragOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragOver(false);
          if (!job.running) openFile(e.dataTransfer.files[0]);
        }}
      >
        <input ref={fileInput} type="file" accept="image/png,image/jpeg,image/webp,image/bmp,image/gif" className="hidden" onChange={(e) => {
            openFile(e.target.files?.[0]);
            // Clear it, so choosing the same file again (e.g. back to the original after edits) still loads it.
            e.target.value = "";
          }} />
        <div className={`rounded-2xl border bg-black/20 min-h-[420px] grid place-items-center p-4 ${dragOver ? "border-emerald-400 border-dashed" : "border-line"}`}>
          {job.running ? (
            <JobProgress job={job} shape={[tw, th]} />
          ) : showResult && job.result ? (
            <div className="text-center space-y-3">
              <BeforeAfter before={resultBefore ?? ""} after={fileUrl(p.info.images_dir, job.result.file)} alt={job.result.prompt} />
              <div className="flex flex-wrap justify-center gap-2">
                <button className={btnPrimary} onClick={keepEditing}>
                  <Icon name="edit" size={16} /> Keep editing this result
                </button>
                <button className={btnGhost} onClick={() => setShowResult(false)}>
                  <Icon name="refresh" size={16} /> Try again on the original
                </button>
                <button className={btnGhost} onClick={() => api.openFolder("images")}>
                  <Icon name="folder" size={16} /> Open folder
                </button>
              </div>
            </div>
          ) : src ? (
            <div className="text-center space-y-3 w-full">
              <div className="relative inline-block max-w-full">
                <img src={src.url} alt="Picture to edit" className="block max-h-[62vh] max-w-full rounded-xl" draggable={false} />
                {retouch && (
                  <canvas
                    ref={canvasRef}
                    aria-label="Paint over the area to change"
                    className="absolute inset-0 h-full w-full rounded-xl opacity-50 touch-none"
                    style={{ cursor: "crosshair" }}
                    onPointerDown={(e) => {
                      e.currentTarget.setPointerCapture(e.pointerId);
                      const pt = point(e);
                      drawing.current = pt;
                      stroke(pt, pt, pt.scale);
                      if (!erase) setPainted(true);
                    }}
                    onPointerMove={(e) => {
                      if (!drawing.current) return;
                      const pt = point(e);
                      stroke(drawing.current, pt, pt.scale);
                      drawing.current = pt;
                    }}
                    onPointerUp={() => {
                      drawing.current = null;
                      if (erase && canvasRef.current) setPainted(hasPaint(canvasRef.current));
                    }}
                  />
                )}
              </div>
              {job.error && <div className="text-sm text-red-300 whitespace-pre-wrap selectable">{job.error}</div>}
              <div className="flex justify-center gap-2">
                <button className={btnGhost} onClick={() => fileInput.current?.click()} disabled={job.running}>
                  <Icon name="upload" size={16} /> Choose another picture
                </button>
              </div>
            </div>
          ) : (
            <button onClick={() => fileInput.current?.click()} className="flex flex-col items-center gap-3 text-muted hover:text-white p-10 rounded-xl">
              <Icon name="upload" size={44} />
              <span className="text-base">Drop a picture here, paste it (Ctrl+V), or click to choose one</span>
              <span className="text-xs">PNG, JPEG or WebP. It stays on this drive.</span>
              {loadError && <span className="text-sm text-red-300">{loadError}</span>}
            </button>
          )}
        </div>
        {p.history}
      </div>
    </div>
  );
}
