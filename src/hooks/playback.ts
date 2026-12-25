import { useSyncExternalStore } from "react";
import { call } from "../lib/api";
import type { Playback } from "../lib/types";
const idle: Playback = {
  playing: false,
  looping: false,
  position: 0,
  duration: 0,
  volume: 0.75,
  sampleId: "",
  error: null,
};
let snapshot = idle;
let rowSnapshot = { playing: false, progress: 0 };
const inactiveRow = Object.freeze({ playing: false, progress: 0 });
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setTimeout> | undefined;
/** How often the player is asked for its state: often enough for a smooth
 *  playhead while a sound plays or loads, rarely otherwise. Anything the user
 *  starts here speeds it up at once (`quicken`). */
const BUSY_MS = 120;
const IDLE_MS = 1000;
let wait = IDLE_MS;
let polling = false;
let desiredSample: string | undefined;
let selectionEpoch = 0;
let requestSequence = Date.now();
let requestedId = 0;
let seekId = Date.now();
let awaitingSeek: number | undefined;
function busy() {
  return snapshot.playing || desiredSample !== undefined || awaitingSeek !== undefined ||
    snapshot.state === "connecting" || snapshot.state === "buffering" || snapshot.state === "seeking";
}
function schedule() {
  clearTimeout(timer);
  timer = undefined;
  if (!listeners.size) return;
  wait = busy() && document.visibilityState !== "hidden" ? BUSY_MS : IDLE_MS;
  timer = setTimeout(() => void poll().finally(schedule), wait);
}
/** Something was just started or changed: do not wait out an idle pause. */
function quicken() {
  if (listeners.size && wait !== BUSY_MS) schedule();
}
export function beginPlaybackSelection(id: string) {
  desiredSample = id;
  requestedId = requestSequence = Math.max(requestSequence + 1, Date.now());
  selectionEpoch++;
  awaitingSeek = undefined;
  snapshot = { ...snapshot, sampleId: id, state: "connecting", playing: false,
    position: 0, duration: 0, error: null, errorKind: null };
  rowSnapshot = { playing: false, progress: 0 };
  listeners.forEach(f => f());
  quicken();
  return requestedId;
}
export function failPlaybackSelection(id: string, requestId: number) {
  if (desiredSample !== id || requestedId !== requestId) return;
  selectionEpoch++;
  snapshot = { ...snapshot, state: "error", playing: false,
    error: "Playback could not start. Try again.", errorKind: "unknown" };
  listeners.forEach(f => f());
}

async function poll() {
  if (polling) return;
  polling = true;
  const epoch = selectionEpoch;
  try {
    const next = await call<Playback>("playback_status");
    if (awaitingSeek !== undefined) return;
    if (next.requestId !== undefined && next.requestId < requestedId) return;
    if (epoch !== selectionEpoch || (desiredSample && next.sampleId !== desiredSample)) return;
    desiredSample = undefined;
    if (
      Object.keys(next).every(
        (k) => next[k as keyof Playback] === snapshot[k as keyof Playback],
      )
    )
      return;
    snapshot = next;
    rowSnapshot = {
      playing: next.playing,
      progress: next.duration > 0 ? next.position / next.duration : 0,
    };
    listeners.forEach((f) => f());
  } catch {
    /* Offline catalog and UI remain usable without an audio device. */
  } finally {
    polling = false;
  }
}
function subscribe(listener: () => void) {
  listeners.add(listener);
  if (listeners.size === 1) void poll().finally(schedule);
  return () => {
    listeners.delete(listener);
    if (!listeners.size) {
      clearTimeout(timer);
      timer = undefined;
    }
  };
}
export function usePlayback() {
  return useSyncExternalStore(
    subscribe,
    () => snapshot,
    () => idle,
  );
}
/** Only whether a sound plays: does not re-render while the position moves. */
export function usePlaying() {
  return useSyncExternalStore(subscribe, () => snapshot.playing, () => false);
}
export function useSamplePlayback(id: string) {
  return useSyncExternalStore(
    subscribe,
    () => (snapshot.sampleId === id ? rowSnapshot : inactiveRow),
    () => inactiveRow,
  );
}
export function getPlayback() {
  return snapshot;
}
export async function controlPlayback(action: string, value?: number) {
  const request = requestedId || null;
  if (action === "seek" && value !== undefined && Number.isFinite(value) && snapshot.sampleId) {
    const id = seekId = Math.max(seekId + 1, Date.now());
    awaitingSeek = id;
    selectionEpoch++;
    snapshot = { ...snapshot, position: value, state: "seeking", playing: false };
    rowSnapshot = { playing: false, progress: snapshot.duration > 0 ? value / snapshot.duration : 0 };
    listeners.forEach(f => f());
    try {
      await call("playback_control", { action, value, requestId: request, seekId: id });
    } finally {
      if (awaitingSeek === id) awaitingSeek = undefined;
      void poll().finally(quicken);
    }
    return;
  }
  await call("playback_control", { action, value: value ?? null, requestId: request });
  void poll().finally(quicken);
}

// Share one intent timer across virtualized rows; crossing rows cancels stale intent.
let warmTimer: ReturnType<typeof setTimeout> | undefined;
let warmId = "";
export function warmSample(id: string) {
  if (warmId === id) return;
  clearTimeout(warmTimer);
  warmId = id;
  warmTimer = setTimeout(() => {
    warmTimer = undefined;
    void call("warm_preview", { id }).catch(() => {});
    // Native preparation expires after 15 seconds; allow a later hover to refresh it.
    warmId = "";
  }, 120);
}
export function cancelWarmSample() {
  clearTimeout(warmTimer);
  warmTimer = undefined;
  warmId = "";
}
