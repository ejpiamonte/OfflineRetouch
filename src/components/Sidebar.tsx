import type { EngineStatus, Hardware } from "../lib/types";
import { Icon } from "./icons";
import { EngineDot, engineLabel } from "./ui";

export type View = "edit" | "create" | "models" | "settings";

interface Props {
  view: View;
  setView: (v: View) => void;
  status: EngineStatus;
  hardware: Hardware | null;
}

export function Sidebar(p: Props) {
  const nav = (v: View, icon: string, label: string) => (
    <button
      onClick={() => p.setView(v)}
      aria-current={p.view === v ? "page" : undefined}
      className={`flex items-center gap-3 w-full rounded-lg px-3 py-2 text-sm ${p.view === v ? "bg-white/10 text-white" : "text-neutral-300 hover:bg-white/5"}`}
    >
      <Icon name={icon} />
      {label}
    </button>
  );

  return (
    <aside className="w-56 shrink-0 bg-side flex flex-col h-full border-r border-black/30">
      <div className="px-4 pt-4 pb-3 flex items-center gap-2">
        <div className="w-8 h-8 rounded-lg bg-gradient-to-br from-fuchsia-500 to-indigo-700 grid place-items-center">
          <Icon name="brush" size={16} />
        </div>
        <div className="leading-tight">
          <div className="text-sm font-semibold">OfflineRetouch</div>
          <div className="text-[11px] text-muted">Offline · private</div>
        </div>
      </div>

      <div className="px-3 pt-2 space-y-1 flex-1">
        {nav("edit", "edit", "Edit a picture")}
        {nav("create", "image", "Create a picture")}
        {nav("models", "chip", "Models")}
        {nav("settings", "settings", "Settings")}
      </div>

      <div className="border-t border-white/5 px-4 py-3 text-[11px] text-muted space-y-1">
        <div className="flex items-center gap-2" title={p.status.image.message ?? ""}>
          <EngineDot info={p.status.image} /> <span className="truncate">{engineLabel(p.status.image)}</span>
        </div>
        {p.hardware && (
          <div className="pt-1">
            {(p.hardware.ram_total_mb / 1024).toFixed(0)} GB RAM · {p.hardware.tier.toUpperCase()} tier
          </div>
        )}
      </div>
    </aside>
  );
}
