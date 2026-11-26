import type { ReactNode } from "react";
import type { EngineInfo, Fit, ModelView } from "../lib/types";

export function FitBadge({ m, task }: { m: ModelView; task?: "edit" | "create" }) {
  if (!m.installed) return <Badge tone="gray">Available in the full drive build</Badge>;
  const rec = task === "create" ? m.recommended_create : task === "edit" ? m.recommended : m.recommended || m.recommended_create;
  if (rec) return <Badge tone="green">Recommended</Badge>;
  const map: Record<Fit, [string, "green" | "amber" | "red"]> = {
    good: ["Runs well", "green"],
    slow: ["May be slow", "amber"],
    too_large: ["Too large for this PC", "red"],
  };
  const [label, tone] = map[m.fit];
  return <Badge tone={tone}>{label}</Badge>;
}

export function Badge({ tone, children }: { tone: "green" | "amber" | "red" | "gray" | "blue"; children: ReactNode }) {
  const cls = {
    green: "bg-emerald-500/15 text-emerald-300",
    amber: "bg-amber-500/15 text-amber-300",
    red: "bg-red-500/15 text-red-300",
    gray: "bg-white/10 text-neutral-300",
    blue: "bg-sky-500/15 text-sky-300",
  }[tone];
  return <span className={`inline-flex items-center rounded-full px-2 py-0.5 text-[11px] font-medium whitespace-nowrap ${cls}`}>{children}</span>;
}

export function EngineDot({ info }: { info: EngineInfo }) {
  const color =
    info.state === "ready"
      ? "bg-emerald-400"
      : info.state === "starting"
        ? "bg-amber-400 animate-pulse"
        : info.state === "error"
          ? "bg-red-400"
          : "bg-neutral-500";
  return <span className={`inline-block w-2 h-2 rounded-full ${color}`} />;
}

export function engineLabel(info: EngineInfo): string {
  switch (info.state) {
    case "ready":
      return `Ready · ${info.backend === "cpu" ? "CPU" : info.backend === "vulkan" ? "GPU (Vulkan)" : "GPU (CUDA)"}`;
    case "starting":
      return info.message ?? "Loading…";
    case "error":
      return "Failed to start";
    default:
      return info.message ?? "Not loaded";
  }
}

/** Small inline loading spinner (inherits text colour). */
export function Spinner({ size = 14, className = "" }: { size?: number; className?: string }) {
  return (
    <span
      aria-hidden
      className={`inline-block shrink-0 rounded-full border-2 border-current border-r-transparent animate-spin ${className}`}
      style={{ width: size, height: size }}
    />
  );
}

/** "45s", "7m 05s", "1h 02m". */
export function formatDuration(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${String(s % 60).padStart(2, "0")}s`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, "0")}m`;
}

export function Toggle({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label?: string }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      className={`relative w-10 h-6 rounded-full transition-colors ${checked ? "bg-accent" : "bg-neutral-600"}`}
    >
      <span className={`absolute top-0.5 left-0.5 w-5 h-5 rounded-full bg-white transition-transform ${checked ? "translate-x-4" : ""}`} />
    </button>
  );
}

export function Section({ title, children, actions }: { title: string; children: ReactNode; actions?: ReactNode }) {
  return (
    <section className="mb-8">
      <div className="flex items-center justify-between mb-3">
        <h2 className="text-sm font-semibold uppercase tracking-wide text-muted">{title}</h2>
        {actions}
      </div>
      {children}
    </section>
  );
}

export const btn = "inline-flex items-center gap-2 rounded-lg px-3 py-2 text-sm font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed";
export const btnPrimary = `${btn} bg-white text-black hover:bg-neutral-200`;
export const btnGhost = `${btn} bg-white/5 hover:bg-white/10 text-neutral-200`;
export const input = "w-full rounded-lg bg-panel border border-line px-3 py-2 text-sm outline-none focus:border-neutral-400";
