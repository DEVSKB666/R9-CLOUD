// App-wide state of the stem separation job. The backend runs the job on its
// own thread; this store keeps its progress alive while the user browses
// other pages, drives the top-bar indicator and hands the result back to the
// Stems page.
import { useSyncExternalStore } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { call } from "../../lib/api";
import type { JobProgress, StemSet } from "./useStems";

export interface StemsJobState {
  job: JobProgress | null;
  song: string;
  /** Finished split the user has not opened yet. */
  result: StemSet | null;
  unseen: boolean;
  /** Bumped when a split finishes, so history lists refresh. */
  historyVersion: number;
}

const initial: StemsJobState = { job: null, song: "", result: null, unseen: false, historyVersion: 0 };
let state = initial;
const listeners = new Set<() => void>();
const doneListeners = new Set<(set: StemSet) => void>();
let listening = false;

function set(next: Partial<StemsJobState>) {
  state = { ...state, ...next };
  listeners.forEach((f) => f());
}

export const isRunning = (job: JobProgress | null) =>
  !!job && !["done", "error", "cancelled"].includes(job.stage);

const fileName = (path: string) => path.split(/[\\/]/).pop() ?? path;

/** Apply one `stems-progress` event (also used by the UI preview and tests). */
export function applyProgress(payload: JobProgress) {
  if (state.job && payload.jobId !== state.job.jobId && isRunning(state.job)) return;
  const song = payload.song ?? state.song;
  if (payload.stage === "done" && payload.result) {
    set({ job: payload, song, result: payload.result, unseen: true, historyVersion: state.historyVersion + 1 });
    doneListeners.forEach((f) => f(payload.result!));
  } else {
    set({ job: payload, song });
  }
}

/** Start listening once for the whole app; recovers a job after a reload. */
export function ensureStemsListener() {
  if (listening || !isTauri()) return;
  listening = true;
  void import("@tauri-apps/api/event").then(({ listen }) =>
    listen<JobProgress>("stems-progress", (e) => applyProgress(e.payload)),
  );
  void call<JobProgress | null>("stems_job")
    .then((job) => {
      if (job && !state.job) set({ job, song: job.song ?? "" });
    })
    .catch(() => {});
}

export async function startStems(path: string, options: Record<string, unknown>) {
  const jobId = await call<string>("stems_start", { path, options });
  set({ job: { jobId, stage: "decoding" }, song: fileName(path), result: null, unseen: false });
  return jobId;
}

export function cancelStems() {
  if (state.job && isRunning(state.job)) void call("stems_cancel", { jobId: state.job.jobId }).catch(() => {});
}

/** The finished split, marked as seen. */
export function takeResult(): StemSet | null {
  const result = state.result;
  if (state.unseen) set({ unseen: false });
  return result;
}

/** Hide a finished, failed or cancelled job from the indicator. */
export function dismissJob() {
  if (!isRunning(state.job)) set({ job: null, unseen: false });
}

export function onStemsDone(listener: (set: StemSet) => void) {
  doneListeners.add(listener);
  return () => {
    doneListeners.delete(listener);
  };
}

export function useStemsJob() {
  return useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => listeners.delete(f);
    },
    () => state,
  );
}

/** Test helper. */
export function resetStemsJob() {
  state = initial;
  listeners.forEach((f) => f());
}
