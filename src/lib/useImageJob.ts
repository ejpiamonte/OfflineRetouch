import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { ImageEvent, ImageRecord, ImageRequest } from "./types";
import { formatDuration } from "../components/ui";

export interface Progress {
  label: string;
  stage: string | null;
  completed: number | null;
  total: number | null;
  /** Local clock (ms) when sampling began and when the latest step finished; drives the ETA. */
  samplingStart: number | null;
  stepAt: number | null;
  stepDone: number;
  /** From the `started` event: where it runs, the backend's estimate and when the job was submitted. */
  onGpu: boolean | null;
  estimate: number | null;
  submittedAt: number | null;
}

const NO_PROGRESS: Progress = {
  label: "Starting…",
  stage: null,
  completed: null,
  total: null,
  samplingStart: null,
  stepAt: null,
  stepDone: 0,
  onGpu: null,
  estimate: null,
  submittedAt: null,
};

const STAGES: Record<string, string> = {
  queued: "Queued",
  waiting: "Waiting",
  preparing: "Loading model",
  vae_encode: "Reading your picture",
  conditioning: "Reading your instructions",
  sampling: "Painting",
  vae_decode: "Finishing",
  encoding: "Saving",
};

/** One image job at a time: runs it, and tracks progress, live preview, result and error. */
export function useImageJob(onFinished: () => void, setBusy: (b: boolean) => void) {
  const [progress, setProgress] = useState<Progress | null>(null);
  const [preview, setPreview] = useState<string | null>(null);
  const [result, setResult] = useState<ImageRecord | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const startedAt = useRef(0);
  const running = progress !== null;

  // Tick once a second while running so elapsed time and the ETA count live between engine updates.
  useEffect(() => {
    if (!running) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [running]);

  const run = async (req: ImageRequest): Promise<ImageRecord | null> => {
    setError(null);
    setPreview(null);
    setResult(null);
    setBusy(true);
    startedAt.current = Date.now();
    setNow(startedAt.current);
    setProgress(NO_PROGRESS);
    let lastEventAt = startedAt.current;
    let done: ImageRecord | null = null;
    const onEvent = (ev: ImageEvent) => {
      switch (ev.type) {
        case "status":
          setProgress((pr) => ({ ...(pr ?? NO_PROGRESS), label: ev.message }));
          break;
        case "started": {
          // Also sent again after an automatic retry, so the step timing starts over.
          const t = Date.now();
          lastEventAt = t;
          const onGpu = ev.on_gpu ?? (ev.backend ? ev.backend !== "cpu" : null);
          setProgress((pr) => ({
            ...(pr ?? NO_PROGRESS),
            label: onGpu === false ? "Starting on the processor" : onGpu ? "Starting on the graphics card" : "Starting…",
            stage: null,
            completed: null,
            total: null,
            samplingStart: null,
            stepAt: null,
            stepDone: 0,
            onGpu,
            estimate: ev.seconds_estimate ?? null,
            submittedAt: t,
          }));
          break;
        }
        case "progress": {
          const t = Date.now();
          const prevEventAt = lastEventAt;
          lastEventAt = t;
          setProgress((pr) => {
            const prev = pr ?? NO_PROGRESS;
            let { samplingStart, stepAt, stepDone } = prev;
            if (ev.stage === "sampling") {
              const n = ev.completed ?? 0;
              if (samplingStart === null || n < stepDone) {
                samplingStart = n > 0 ? prevEventAt : t;
                stepDone = n;
                stepAt = n > 0 ? t : null;
              } else if (n > stepDone) {
                stepDone = n;
                stepAt = t;
              }
            }
            return { ...prev, label: STAGES[ev.stage] ?? ev.stage, stage: ev.stage, completed: ev.completed, total: ev.total, samplingStart, stepAt, stepDone };
          });
          if (ev.preview) setPreview(`data:image/png;base64,${ev.preview}`);
          break;
        }
        case "done":
          done = ev.image;
          setResult(ev.image);
          break;
        case "error":
          if (ev.message !== "Cancelled") setError(ev.message);
          break;
      }
    };
    try {
      await api.generateImage(req, onEvent);
    } catch (e) {
      setError(String(e));
    } finally {
      setProgress(null);
      setBusy(false);
      onFinished();
    }
    return done;
  };

  const elapsedSec = running ? (now - startedAt.current) / 1000 : 0;
  const pct = progress?.total ? Math.round(((progress.completed ?? 0) / progress.total) * 100) : null;

  // Rough time left: from the measured time per step once one has finished, else the backend's estimate.
  let etaText: string | null = null;
  if (progress) {
    const { samplingStart, stepAt, stepDone, total, estimate: est, submittedAt } = progress;
    const fromSteps = progress.stage === "sampling" && total && samplingStart !== null && stepAt !== null && stepDone >= 1;
    if (progress.stage === "vae_decode" || progress.stage === "encoding") {
      etaText = "almost done";
    } else if (fromSteps) {
      const perStep = (stepAt - samplingStart) / stepDone;
      const left = (perStep * (total - stepDone) - (now - stepAt)) / 1000;
      etaText = stepDone >= total || left < 5 ? "almost done" : `about ${formatDuration(left)} left`;
    } else if (est != null && submittedAt !== null) {
      const left = est - (now - submittedAt) / 1000;
      etaText = left >= 5 ? `about ${formatDuration(left)} left` : left > -30 ? "almost done" : "taking a bit longer than expected";
    } else if (progress.stage === "sampling") {
      etaText = "estimating time left…";
    }
  }
  const whereText = progress?.onGpu === true ? "on graphics card" : progress?.onGpu === false ? "on processor" : null;

  return { run, cancel: () => api.cancelImage(), running, progress, preview, result, setResult, error, setError, elapsedSec, pct, etaText, whereText };
}

export type ImageJob = ReturnType<typeof useImageJob>;

/** "about 17 s" / "about 4 min". */
export function roughTime(seconds: number): string {
  return seconds < 90 ? `about ${Math.max(1, Math.round(seconds))} s` : `about ${Math.round(seconds / 60)} min`;
}
