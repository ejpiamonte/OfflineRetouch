import { useEffect, useState } from "react";
import { api } from "../lib/api";
import type { AppInfo, LicenseFile, Settings } from "../lib/types";
import { Icon } from "./icons";
import { btnGhost, Section, Toggle } from "./ui";

interface Props {
  info: AppInfo;
  settings: Settings;
  onSave: (s: Settings) => Promise<void>;
}

export function SettingsView({ info, settings, onSave }: Props) {
  const [forceCpu, setForceCpu] = useState(settings.force_cpu);
  const [licenses, setLicenses] = useState<LicenseFile[] | null>(null);
  const [openLicense, setOpenLicense] = useState<string | null>(null);

  useEffect(() => setForceCpu(settings.force_cpu), [settings.force_cpu]);

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-3xl mx-auto px-6 py-8">
        <h1 className="text-2xl font-semibold mb-6">Settings</h1>

        <Section title="Performance">
          <div className="flex items-center justify-between">
            <div>
              <div className="text-sm">Use CPU only</div>
              <div className="text-xs text-muted">Turn on if pictures come out broken or the app crashes on this PC's graphics card. Much slower.</div>
            </div>
            <Toggle
              checked={forceCpu}
              onChange={(v) => {
                setForceCpu(v);
                onSave({ ...settings, force_cpu: v });
              }}
              label="Use CPU only"
            />
          </div>
        </Section>

        <Section title="Your data">
          <div className="text-sm text-neutral-300">
            Your pictures, edits, history and settings are stored only on this drive:
            <code className="block mt-1 text-xs text-muted selectable">{info.data_dir}</code>
          </div>
          <div className="flex gap-2 mt-3">
            <button className={btnGhost} onClick={() => api.openFolder("images")}>
              <Icon name="folder" size={16} /> Open pictures folder
            </button>
            <button className={btnGhost} onClick={() => api.openFolder("data")}>
              <Icon name="folder" size={16} /> Open data folder
            </button>
            <button className={btnGhost} onClick={() => api.openFolder("logs")}>
              <Icon name="folder" size={16} /> Open logs
            </button>
          </div>
        </Section>

        <Section title="Licenses & notices">
          <p className="text-sm text-neutral-300 mb-3">
            This app is built from free and open-source software and openly licensed AI models. You are responsible for how you use the pictures you make;
            some model licenses (e.g. CreativeML OpenRAIL-M) include use restrictions.
          </p>
          {licenses === null ? (
            <button className={btnGhost} onClick={async () => setLicenses(await api.readLicenses())}>
              Show licenses
            </button>
          ) : licenses.length === 0 ? (
            <div className="text-sm text-muted">No license files found in the drive's licenses folder.</div>
          ) : (
            <div className="rounded-xl border border-line divide-y divide-line">
              {licenses.map((l) => (
                <div key={l.name}>
                  <button
                    className="w-full text-left px-4 py-2 text-sm hover:bg-white/5 flex items-center justify-between"
                    onClick={() => setOpenLicense(openLicense === l.name ? null : l.name)}
                    aria-expanded={openLicense === l.name}
                  >
                    {l.name}
                    <Icon name="down" size={14} className={openLicense === l.name ? "rotate-180" : ""} />
                  </button>
                  {openLicense === l.name && <pre className="px-4 pb-4 text-xs text-muted whitespace-pre-wrap max-h-80 overflow-y-auto selectable">{l.content}</pre>}
                </div>
              ))}
            </div>
          )}
        </Section>

        <div className="text-xs text-muted pb-8">
          OfflineRetouch {info.version} · Runs fully offline · Drive: {info.root}
        </div>
      </div>
    </div>
  );
}
