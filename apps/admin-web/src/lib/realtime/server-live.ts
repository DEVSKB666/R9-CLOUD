import { useSyncExternalStore } from "react";
import type { HostSample } from "@/features/types";

/** One container as the host agent reports it (no environment, no labels). */
export interface ContainerView {
  id: string;
  name: string;
  short: string;
  project: string;
  service: string;
  image: string;
  state: string;
  status: string;
  health: string;
  oomKilled: boolean;
  exitCode: number;
  startedAt: number | null;
  restarts: number;
  restartPolicy: string;
  networkMode: string;
  critical: boolean;
  /** Percent of one CPU core. */
  cpu: number;
  cpuLimit: number | null;
  mem: number;
  memLimit: number | null;
  netRx: number;
  netTx: number;
  rxRate: number;
  txRate: number;
  blkRead: number;
  blkWrite: number;
  pids: number;
  size: number;
  imageSize: number;
}

/** A host service (systemd unit) read from cgroups. Shown, never controlled. */
export interface HostService {
  name: string;
  mem: number;
  cpu: number;
  oomKills: number;
  tasks: number;
}

export interface Cdn {
  listeners: number;
  events5m: number;
  mediaOut: number;
  apiOut: number;
  edgeOut: number;
  edgeIn: number;
}

export interface ServerSnapshot {
  at: number;
  containers: ContainerView[];
  services: HostService[];
  totals: { images?: { count: number; bytes: number }; volumes?: { count: number; bytes: number }; buildCache?: number };
}

export interface ServerPayload {
  agent: { connected: boolean; error: string };
  snapshot: ServerSnapshot | null;
  cdn: Cdn;
  host: HostSample | null;
}

export interface ContainerPoint {
  at: number;
  cpu: number;
  mem: number;
  rx: number;
  tx: number;
}

export interface CdnPoint {
  at: number;
  edgeOut: number;
  edgeIn: number;
  mediaOut: number;
  apiOut: number;
  listeners: number;
}

interface State {
  latest: ServerPayload | null;
  containers: Record<string, ContainerPoint[]>;
  cdn: CdnPoint[];
}

/** 15 minutes at one point every 5 s. */
const CAPACITY = 180;
let state: State = { latest: null, containers: {}, cdn: [] };
const listeners = new Set<() => void>();

const keep = <T,>(list: T[], item: T) => (list.length >= CAPACITY ? [...list.slice(list.length - CAPACITY + 1), item] : [...list, item]);

export function pushServer(payload: ServerPayload, at = payload.snapshot?.at ?? Date.now()) {
  const containers: Record<string, ContainerPoint[]> = {};
  for (const c of payload.snapshot?.containers ?? []) {
    const previous = state.containers[c.id] ?? [];
    containers[c.id] = previous.at(-1)?.at === at ? previous : keep(previous, { at, cpu: c.cpu, mem: c.mem, rx: c.rxRate, tx: c.txRate });
  }
  const cdn = state.cdn.at(-1)?.at === at ? state.cdn : keep(state.cdn, { at, ...payload.cdn });
  state = { latest: payload, containers, cdn };
  for (const l of listeners) l();
}

/** The current store, outside React. */
export function serverState(): State {
  return state;
}

/** Test hook. */
export function resetServer() {
  state = { latest: null, containers: {}, cdn: [] };
  for (const l of listeners) l();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

const empty: State = { latest: null, containers: {}, cdn: [] };

/** The latest server view and its recent history. Re-renders on each update. */
export function useServerLive(): State {
  return useSyncExternalStore(subscribe, () => state, () => empty);
}
