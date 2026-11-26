import { useState } from "react";
import { gb } from "../lib/api";
import type { AppInfo, ModelsResponse } from "../lib/types";
import { Icon } from "./icons";
import { btnPrimary } from "./ui";

export function FirstRun({ info, models, onAccept }: { info: AppInfo; models: ModelsResponse; onAccept: () => void }) {
  const [agree, setAgree] = useState(false);
  const hw = info.hardware;
  const edit = models.models.find((m) => m.id === models.active_edit);
  const instructOnThisPc = models.models.find((m) => m.installed && m.capabilities.includes("edit") && m.fit !== "too_large");

  return (
    <div className="fixed inset-0 z-50 bg-black/70 grid place-items-center p-6">
      <div className="w-full max-w-2xl rounded-2xl bg-[#262626] border border-line shadow-2xl max-h-[92vh] overflow-y-auto">
        <div className="p-7">
          <div className="flex items-center gap-3 mb-4">
            <div className="w-10 h-10 rounded-xl bg-gradient-to-br from-fuchsia-500 to-indigo-700 grid place-items-center">
              <Icon name="brush" />
            </div>
            <div>
              <h1 className="text-xl font-semibold">Welcome to OfflineRetouch</h1>
              <div className="text-sm text-muted">Edit and create pictures with AI, entirely from this drive.</div>
            </div>
          </div>

          <ul className="space-y-2 text-sm text-neutral-300 mb-5">
            <li>• Works with no internet connection. Your pictures never leave this computer.</li>
            <li>• Nothing is installed on this PC. Pictures, history and settings are saved on the drive only.</li>
            <li>• Give it a picture and say what to change, or paint over the part to redo.</li>
          </ul>

          <div className="rounded-xl bg-white/5 p-4 text-sm mb-5">
            <div className="font-medium mb-2">This computer</div>
            <div className="text-neutral-300">
              {gb(hw.ram_total_mb)} memory · {hw.dgpu ? `${hw.dgpu.name} (${gb(hw.dgpu.vram_mb)})` : "no dedicated graphics card"} ·{" "}
              {hw.tier === "low" ? "entry-level" : hw.tier === "mid" ? "mid-range" : "high-end"} setup
            </div>
            <div className="text-neutral-300 mt-1">
              Selected for editing: <b>{edit?.name ?? "no editing model found"}</b>. You can change models any time.
            </div>
            {edit && !edit.capabilities.includes("edit") && instructOnThisPc && (
              <div className="text-xs text-amber-200/90 mt-2">
                {instructOnThisPc.name} can follow plain instructions ("make the background blue") but is slow on this PC. Pick it in the editor if you
                don't mind waiting.
              </div>
            )}
          </div>

          <div className="rounded-xl border border-amber-500/30 bg-amber-500/6 p-4 text-sm mb-5">
            <div className="font-medium flex items-center gap-2 mb-2">
              <Icon name="shield" size={16} /> Your responsibility
            </div>
            <p className="text-neutral-300 leading-relaxed">
              This app adds no content filter of its own. You are solely responsible for the pictures you edit, create and share, and you must follow the
              law where you live. Only edit pictures of real people with their consent; never create sexual content involving minors, or pictures meant to
              deceive, harass or defame. The included models are released under their own licenses (see Settings → Licenses), and some, such as CreativeML
              OpenRAIL-M for Stable Diffusion, forbid these uses explicitly. Using the app means you agree to those terms.
            </p>
          </div>

          <label className="flex items-start gap-3 text-sm cursor-pointer mb-6">
            <input type="checkbox" className="mt-1" checked={agree} onChange={(e) => setAgree(e.target.checked)} />
            <span>I understand and accept these terms.</span>
          </label>

          <button className={btnPrimary + " w-full justify-center py-2.5"} disabled={!agree} onClick={onAccept}>
            Start
          </button>
        </div>
      </div>
    </div>
  );
}
