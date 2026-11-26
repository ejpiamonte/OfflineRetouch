import { useCallback, useEffect, useState } from "react";
import { api, onEngineStatus } from "./lib/api";
import type { AppInfo, EngineStatus, ImageRecord, ModelsResponse, Settings } from "./lib/types";
import { CreateView, type CreateRequest } from "./components/CreateView";
import { EditView, type EditRequest } from "./components/EditView";
import { FirstRun } from "./components/FirstRun";
import { Gallery, Viewer } from "./components/ImageParts";
import { ModelsView } from "./components/ModelsView";
import { SettingsView } from "./components/SettingsView";
import { Sidebar, type View } from "./components/Sidebar";

const EMPTY_STATUS: EngineStatus = { image: { state: "stopped", model_id: null, backend: null, message: null } };

export default function App() {
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [models, setModels] = useState<ModelsResponse>({ models: [], active_edit: null, active_create: null });
  const [status, setStatus] = useState<EngineStatus>(EMPTY_STATUS);
  const [view, setView] = useState<View>("edit");
  /** One job at a time: both views share the engine and the PC's memory. */
  const [busy, setBusy] = useState(false);
  /** Create is mounted on first visit and then kept, so a running job survives navigation. */
  const [createOpened, setCreateOpened] = useState(false);
  const [gallery, setGallery] = useState<ImageRecord[]>([]);
  const [viewing, setViewing] = useState<ImageRecord | null>(null);
  const [editRequest, setEditRequest] = useState<EditRequest | null>(null);
  const [createRequest, setCreateRequest] = useState<CreateRequest | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);

  useEffect(() => {
    const unlisten = onEngineStatus(setStatus);
    (async () => {
      try {
        const [i, m, st, g] = await Promise.all([api.appInfo(), api.listModels(), api.engineStatus(), api.listImages()]);
        setInfo(i);
        setSettings(i.settings);
        setModels(m);
        setStatus(st);
        setGallery(g);
      } catch (e) {
        setFatal(String(e));
      }
    })();
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  useEffect(() => {
    if (view === "create") setCreateOpened(true);
  }, [view]);

  const saveSettings = useCallback(async (s: Settings) => {
    setSettings(await api.saveSettings(s));
    setModels(await api.listModels());
  }, []);

  const pickModel = useCallback(async (id: string) => {
    await api.setActiveModel(id);
    const [m, i] = await Promise.all([api.listModels(), api.appInfo()]);
    setModels(m);
    setSettings(i.settings);
  }, []);

  // A job finished: show it in the history, and pick up the model it made active on the server.
  const onFinished = useCallback(async (r: ImageRecord | null) => {
    if (r) setGallery((g) => [r, ...g.filter((x) => x.id !== r.id)]);
    try {
      const [m, i] = await Promise.all([api.listModels(), api.appInfo()]);
      setModels(m);
      setSettings((cur) => (cur ? { ...cur, active_image: i.settings.active_image } : i.settings));
    } catch {
      /* keep what we have */
    }
  }, []);

  const editPicture = useCallback((r: ImageRecord, withPrompt = false) => {
    setEditRequest({ folder: "images", file: r.file, prompt: withPrompt ? r.prompt : undefined, nonce: Date.now() });
    setViewing(null);
    setView("edit");
  }, []);

  if (fatal) return <div className="p-8 text-red-300 selectable">Startup error: {fatal}</div>;
  if (!info || !settings) return <div className="h-full grid place-items-center text-muted">Starting…</div>;

  const history = <Gallery info={info} items={gallery} onOpen={setViewing} />;

  return (
    <div className="flex h-full">
      <Sidebar view={view} setView={setView} status={status} hardware={info.hardware} />
      {/* Edit and Create stay mounted (just hidden) when you switch views, so a running job keeps
          updating them and Cancel is there when you come back. */}
      <main className="relative flex-1 min-w-0 h-full">
        <div className={`absolute inset-0 ${view === "edit" ? "" : "invisible"}`} aria-hidden={view !== "edit"}>
          <EditView
            visible={view === "edit"}
            info={info}
            models={models}
            status={status}
            busy={busy}
            setBusy={setBusy}
            onFinished={onFinished}
            request={editRequest}
            history={history}
          />
        </div>
        {createOpened && (
          <div className={`absolute inset-0 ${view === "create" ? "" : "invisible"}`} aria-hidden={view !== "create"}>
            <CreateView
              info={info}
              models={models}
              status={status}
              busy={busy}
              setBusy={setBusy}
              onFinished={onFinished}
              onEdit={(r) => editPicture(r)}
              request={createRequest}
              history={history}
            />
          </div>
        )}
        {view === "models" && (
          <div className="absolute inset-0">
            <ModelsView info={info} models={models} setModels={setModels} onPick={pickModel} busy={busy} />
          </div>
        )}
        {view === "settings" && (
          <div className="absolute inset-0">
            <SettingsView info={info} settings={settings} onSave={saveSettings} />
          </div>
        )}
      </main>

      {viewing && (
        <Viewer
          info={info}
          item={viewing}
          onClose={() => setViewing(null)}
          onDelete={async () => {
            await api.deleteImage(viewing.id);
            setGallery((g) => g.filter((x) => x.id !== viewing.id));
            setViewing(null);
          }}
          onEditAgain={() => editPicture(viewing)}
          onReuse={() => {
            if (viewing.params.mode && viewing.params.source) {
              // Same picture and instruction again, e.g. to try another seed.
              setEditRequest({ folder: "uploads", file: viewing.params.source, prompt: viewing.prompt, nonce: Date.now() });
              setView("edit");
            } else {
              setCreateRequest({ prompt: viewing.prompt, negative: viewing.negative, seed: viewing.params.seed ?? null, nonce: Date.now() });
              setView("create");
            }
            setViewing(null);
          }}
        />
      )}

      {!settings.accepted_notice && <FirstRun info={info} models={models} onAccept={() => saveSettings({ ...settings, accepted_notice: true })} />}
    </div>
  );
}
