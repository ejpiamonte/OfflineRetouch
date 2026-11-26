import { useEffect, useState } from "react";
import { api, fileUrl } from "../lib/api";
import type { AppInfo, ImageRecord } from "../lib/types";
import type { ImageJob } from "../lib/useImageJob";
import { Icon } from "./icons";
import { btnGhost, formatDuration } from "./ui";

/** Longest side of the live preview on screen. */
const PREVIEW_PX = 512;

/** Progress panel while a job runs: live preview, stage, step bar, elapsed and time left. */
export function JobProgress({ job, shape }: { job: ImageJob; shape: [number, number] }) {
  const [small, setSmall] = useState(false);
  const p = job.progress;
  if (!p) return null;
  const [tw, th] = shape;
  const w = tw >= th ? PREVIEW_PX : Math.round((PREVIEW_PX * tw) / th);
  return (
    <div className="text-center w-full" style={{ maxWidth: PREVIEW_PX }}>
      <div className="relative mx-auto mb-2 overflow-hidden rounded-xl bg-white/5" style={{ width: w, maxWidth: "100%", aspectRatio: `${tw} / ${th}` }}>
        {job.preview ? (
          <img
            src={job.preview}
            alt="Preview of the picture being made"
            onLoad={(e) => setSmall(e.currentTarget.naturalWidth < 256)}
            className={`absolute inset-0 h-full w-full object-cover ${small ? "scale-105" : ""}`}
            style={{ filter: small ? "blur(2px)" : undefined }}
          />
        ) : (
          <div className="absolute inset-0 grid place-items-center text-muted animate-pulse">
            <Icon name="image" size={40} />
          </div>
        )}
      </div>
      <div className="text-[11px] text-muted mb-4 h-4">{job.preview ? (small ? "Rough preview. The finished picture will be sharp." : "Live preview") : ""}</div>
      <div className="text-sm" role="status">
        {p.label}
      </div>
      {job.pct !== null && (
        <div className="mt-3 h-1.5 rounded-full bg-white/10 overflow-hidden mx-auto max-w-md">
          <div className="h-full bg-emerald-400 transition-all" style={{ width: `${job.pct}%` }} />
        </div>
      )}
      <div className="text-xs text-muted mt-2 tabular-nums">
        {p.total ? `Step ${p.completed ?? 0} of ${p.total} · ` : ""}
        {formatDuration(job.elapsedSec)} elapsed
        {job.etaText ? ` · ${job.etaText}` : ""}
        {job.whereText ? ` · ${job.whereText}` : ""}
      </div>
    </div>
  );
}

/**
 * Before/after comparison: the result with the original revealed left of a draggable divider.
 * Both are shown at the same size (the result's), so the original is stretched to the result's shape.
 */
export function BeforeAfter({ before, after, alt }: { before: string; after: string; alt: string }) {
  const [pos, setPos] = useState(50);
  return (
    <div className="relative select-none inline-block max-w-full">
      <img src={after} alt={alt} className="block max-h-[62vh] max-w-full rounded-xl" draggable={false} />
      <div className="absolute inset-0 overflow-hidden rounded-xl" style={{ clipPath: `inset(0 ${100 - pos}% 0 0)` }}>
        <img src={before} alt="Original picture" className="h-full w-full object-fill" draggable={false} />
      </div>
      <div className="absolute inset-y-0 w-0.5 bg-white/90 shadow pointer-events-none" style={{ left: `${pos}%` }} />
      <span className="absolute left-2 top-2 rounded bg-black/60 px-1.5 py-0.5 text-[11px]">Before</span>
      <span className="absolute right-2 top-2 rounded bg-black/60 px-1.5 py-0.5 text-[11px]">After</span>
      <input
        type="range"
        min={0}
        max={100}
        value={pos}
        onChange={(e) => setPos(+e.target.value)}
        aria-label="Compare before and after"
        className="absolute inset-x-0 bottom-2 mx-auto w-2/3 opacity-70 hover:opacity-100"
      />
    </div>
  );
}

export function describe(r: ImageRecord): string {
  const p = r.params;
  const what = p.mode === "edit" ? "Edit" : p.mode === "retouch" ? (p.masked ? "Retouch (painted area)" : "Retouch") : "New picture";
  const bits = [what, p.model_name, p.width && p.height ? `${p.width}×${p.height}` : null, p.seconds ? formatDuration(p.seconds) : null];
  return bits.filter(Boolean).join(" · ");
}

/** History of results. Edits show a small "edited" mark. */
export function Gallery({ info, items, onOpen }: { info: AppInfo; items: ImageRecord[]; onOpen: (r: ImageRecord) => void }) {
  if (items.length === 0) return null;
  return (
    <>
      <div className="flex items-center justify-between mt-8 mb-3">
        <h2 className="text-sm font-semibold uppercase tracking-wide text-muted">History</h2>
        <button className={btnGhost} onClick={() => api.openFolder("images")}>
          <Icon name="folder" size={16} /> Open folder
        </button>
      </div>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-3">
        {items.map((g) => (
          <button
            key={g.id}
            onClick={() => onOpen(g)}
            title={g.prompt}
            aria-label={`Open: ${g.prompt}`}
            className="relative aspect-square rounded-xl overflow-hidden border border-line hover:border-neutral-400"
          >
            <img src={fileUrl(info.images_dir, g.file)} alt="" loading="lazy" className="w-full h-full object-cover" />
            {g.params.mode && <span className="absolute left-1.5 top-1.5 rounded bg-black/60 px-1.5 py-0.5 text-[10px]">edited</span>}
          </button>
        ))}
      </div>
    </>
  );
}

/** Full-size view of a history item, with before/after for edits. */
export function Viewer({
  info,
  item,
  onClose,
  onDelete,
  onEditAgain,
  onReuse,
}: {
  info: AppInfo;
  item: ImageRecord;
  onClose: () => void;
  onDelete: () => void;
  /** Load this result into the editor as the next picture to edit. */
  onEditAgain: () => void;
  /** Put the instruction/description and seed back into the form. */
  onReuse: () => void;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  const after = fileUrl(info.images_dir, item.file);
  const before = item.params.source ? fileUrl(info.uploads_dir, item.params.source) : null;
  return (
    <div className="fixed inset-0 z-40 bg-black/85 grid place-items-center p-8" onClick={onClose} role="dialog" aria-modal="true" aria-label="Picture details">
      <div className="max-w-6xl w-full flex gap-6 items-start" onClick={(e) => e.stopPropagation()}>
        <div className="flex-1 min-w-0 grid place-items-center">
          {before ? <BeforeAfter before={before} after={after} alt={item.prompt} /> : <img src={after} alt={item.prompt} className="max-h-[85vh] max-w-full rounded-xl object-contain" />}
        </div>
        <div className="w-72 shrink-0 space-y-3 text-sm">
          <div className="text-muted text-xs">{item.params.mode ? "Instruction" : "Description"}</div>
          <div className="selectable whitespace-pre-wrap">{item.prompt || "(none)"}</div>
          <div className="text-xs text-muted">{describe(item)}</div>
          <div className="flex flex-wrap gap-2 pt-2">
            <button className={btnGhost} onClick={onEditAgain}>
              <Icon name="edit" size={16} /> Edit this picture
            </button>
            <button className={btnGhost} onClick={onReuse}>
              <Icon name="refresh" size={16} /> Reuse settings
            </button>
            <button
              className={btnGhost}
              onClick={() => {
                if (confirm("Delete this picture from the history?")) onDelete();
              }}
            >
              <Icon name="trash" size={16} /> Delete
            </button>
            <button className={btnGhost} onClick={onClose} autoFocus title="Close (Esc)">
              <Icon name="x" size={16} /> Close
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
