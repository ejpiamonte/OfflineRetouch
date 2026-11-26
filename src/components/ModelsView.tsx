import { api, gb } from "../lib/api";
import type { AppInfo, ModelsResponse, ModelView } from "../lib/types";
import { Icon } from "./icons";
import { Badge, btnGhost, FitBadge, Section } from "./ui";

interface Props {
  info: AppInfo;
  models: ModelsResponse;
  setModels: (m: ModelsResponse) => void;
  onPick: (id: string) => Promise<void>;
  busy: boolean;
}

export function ModelsView({ info, models, setModels, onPick, busy }: Props) {
  const hw = info.hardware;

  const card = (m: ModelView) => {
    const inUse = m.id === models.active_edit || m.id === models.active_create;
    const uses = [
      m.capabilities.includes("edit") && "Edits by instruction",
      m.capabilities.includes("retouch") && "Retouches / paints over areas",
      m.capabilities.includes("txt2img") && "Creates new pictures",
    ].filter(Boolean) as string[];
    return (
      <div key={m.id} className={`rounded-xl border p-4 ${inUse ? "border-emerald-500/50 bg-emerald-500/4" : m.installed ? "border-line" : "border-dashed border-line"}`}>
        <div className="flex items-start gap-3">
          <div className="flex-1 min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className={`font-medium ${m.installed ? "" : "text-neutral-400"}`}>{m.name}</span>
              <FitBadge m={m} />
              {m.id === models.active_edit && <Badge tone="blue">Used for editing</Badge>}
              {m.id === models.active_create && <Badge tone="blue">Used for creating</Badge>}
              {m.untested && <Badge tone="gray">Not yet tested</Badge>}
            </div>
            <div className={`text-sm mt-1 ${m.installed ? "text-neutral-300" : "text-muted"}`}>{m.description}</div>
            <div className="flex flex-wrap gap-1.5 mt-2">
              {uses.map((u) => (
                <Badge key={u} tone="gray">
                  {u}
                </Badge>
              ))}
            </div>
            <div className="text-xs text-muted mt-2 space-x-3">
              {m.installed ? <span>{gb(m.size_mb)} on drive</span> : <span>Not on this drive{m.size_mb > 0 ? ` · ${gb(m.size_mb)} download` : ""}</span>}
              {(m.installed || m.size_mb > 0) && <span>~{gb(m.est_memory_mb)} memory</span>}
              <span>License: {m.license}</span>
            </div>
            {m.installed && m.fit !== "good" && <div className="text-xs text-amber-300/90 mt-1">{m.reason}</div>}
          </div>
          {m.installed && !inUse && (
            <button className={btnGhost} disabled={busy || m.fit === "too_large"} onClick={() => onPick(m.id)} aria-label={`Use ${m.name}`}>
              Use
            </button>
          )}
        </div>
      </div>
    );
  };

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-4xl mx-auto px-6 py-8">
        <h1 className="text-2xl font-semibold mb-6">Models</h1>

        <Section title="This computer">
          <div className="rounded-xl border border-line p-4 grid grid-cols-2 md:grid-cols-4 gap-4 text-sm">
            <div>
              <div className="text-xs text-muted">Processor</div>
              <div className="truncate" title={hw.cpu_name}>
                {hw.cpu_name}
              </div>
              <div className="text-xs text-muted">
                {hw.cores ? `${hw.cores} cores · ` : ""}
                {hw.threads} threads{hw.avx2 ? " · AVX2" : " · no AVX2 (slow)"}
              </div>
            </div>
            <div>
              <div className="text-xs text-muted">Memory</div>
              <div>
                {gb(hw.ram_installed_mb || hw.ram_total_mb)}
                {hw.ram_installed_mb ? " installed" : ""}
              </div>
              <div className="text-xs text-muted">{gb(hw.ram_available_mb)} free now</div>
            </div>
            <div>
              <div className="text-xs text-muted">Graphics</div>
              <div className="truncate" title={hw.gpus.map((g) => g.name).join(", ")}>
                {hw.dgpu?.name ?? hw.gpus[0]?.name ?? "None detected"}
              </div>
              <div className="text-xs text-muted">{hw.dgpu ? `${gb(hw.dgpu.vram_mb)} video memory` : "Uses the processor"}</div>
            </div>
            <div>
              <div className="text-xs text-muted">Class</div>
              <div>{hw.tier === "low" ? "Entry (8 GB)" : hw.tier === "mid" ? "Mid-range (16 GB)" : "High-end (32 GB+)"}</div>
              <div className="text-xs text-muted">~{gb(info.budget_mb)} available for AI</div>
            </div>
          </div>
        </Section>

        <Section
          title="Image models"
          actions={
            <div className="flex gap-2">
              <button className={btnGhost} onClick={async () => setModels(await api.rescanModels())}>
                <Icon name="refresh" size={16} /> Rescan
              </button>
              <button className={btnGhost} onClick={() => api.openFolder("models")} title="Open models folder" aria-label="Open models folder">
                <Icon name="folder" size={16} />
              </button>
            </div>
          }
        >
          <div className="space-y-3">{models.models.map(card)}</div>
          <p className="text-xs text-muted mt-3">
            "Use" makes a model the default for everything it can do. A graphics card with 6 GB or more makes instruction editing take seconds instead of
            many minutes.
          </p>
        </Section>
      </div>
    </div>
  );
}
