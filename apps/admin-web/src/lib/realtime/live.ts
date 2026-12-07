import { useSyncExternalStore } from "react";
import type { SystemSnapshot } from "@/features/types";

/** One live sample, pushed by the server every 3 s while Admin is open. */
export interface LivePoint {
  at: number;
  cpu: number | null;
  memory: number | null;
  rx: number | null;
  tx: number | null;
  rpm: number | null;
  p95: number | null;
  errorRate: number | null;
}

/** About 15 minutes at one point per 3 s. Kept across page changes. */
const CAPACITY = 300;
let points: LivePoint[] = [];
const listeners = new Set<() => void>();

function percent(used: number | null | undefined, total: number | null | undefined) {
  return used != null && total ? (used / total) * 100 : null;
}

export function toLivePoint(payload: { host: SystemSnapshot["host"]; api: SystemSnapshot["api"] }, at = Date.now()): LivePoint {
  const h = payload.host;
  const a = payload.api;
  return {
    at,
    cpu: h?.cpuPercent ?? null,
    memory: percent(h?.memory?.usedBytes, h?.memory?.totalBytes),
    rx: h?.network.rxBytesPerSec ?? null,
    tx: h?.network.txBytesPerSec ?? null,
    rpm: a?.requestsPerMinute ?? null,
    p95: a?.p95Ms ?? null,
    errorRate: a?.errorRate ?? null,
  };
}

export function pushLive(point: LivePoint) {
  points = points.length >= CAPACITY ? [...points.slice(points.length - CAPACITY + 1), point] : [...points, point];
  for (const l of listeners) l();
}

export function liveSnapshot(): LivePoint[] {
  return points;
}

/** Test hook. */
export function resetLive() {
  points = [];
  for (const l of listeners) l();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

const empty: LivePoint[] = [];

/** The live window, newest last. Re-renders on every new point. */
export function useLiveMetrics(): LivePoint[] {
  return useSyncExternalStore(subscribe, () => points, () => empty);
}
