// The project the library is matched to: where its tempo came from, and how close
// a sound has to be. The match itself is part of the search query (matchBpm…), so
// lists, counts and "Reset filters" all follow it.
import { useSyncExternalStore } from "react";
import { call } from "../../lib/api";
import type { Query } from "../../lib/types";

export interface Project {
  name: string;
  bpm: number | null;
  /** Estimated from the project's notes, e.g. "F minor". */
  key: string | null;
  modified: number;
}
interface OpenProject {
  status: "closed" | "connecting" | "open";
  project: Project | null;
  live: boolean;
  restart: boolean;
}
export interface MatchState {
  /** "fl" follows the project open in FL Studio; "file" and "typed" stay as they are. */
  source: "fl" | "file" | "typed" | null;
  status: OpenProject["status"] | "checking";
  live: boolean;
  restart: boolean;
  project: Project | null;
  range: number;
  halfDouble: boolean;
  useKey: boolean;
}

export const RANGES = [2, 5, 10];
const KEY = "r9.projectMatch";

function remembered(): Pick<MatchState, "range" | "halfDouble" | "useKey"> {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return {
      range: RANGES.includes(saved.range) ? saved.range : 5,
      halfDouble: saved.halfDouble !== false,
      useKey: saved.useKey === true,
    };
  } catch {
    return { range: 5, halfDouble: true, useKey: false };
  }
}

const fresh = (): MatchState => ({ source: null, status: "checking", live: false, restart: false, project: null, ...remembered() });
let state = fresh();
const listeners = new Set<() => void>();

function set(next: Partial<MatchState>) {
  // The same answer again, as most are while following FL, draws nothing.
  if (Object.entries(next).every(([k, v]) => JSON.stringify(state[k as keyof MatchState]) === JSON.stringify(v))) return;
  state = { ...state, ...next };
  listeners.forEach((listener) => listener());
}

export function useProjectMatch(): MatchState {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => state,
  );
}

export const usable = (bpm: number | null | undefined): bpm is number => bpm != null && bpm >= 20 && bpm <= 400;

export function setOptions(next: Partial<Pick<MatchState, "range" | "halfDouble" | "useKey">>) {
  set(next);
  const { range, halfDouble, useKey } = state;
  try {
    localStorage.setItem(KEY, JSON.stringify({ range, halfDouble, useKey }));
  } catch {
    /* storage unavailable */
  }
}

let asked = 0;
/** Ask FL Studio about its open project. A project the user chose is kept unless `take`. */
export async function askFl(take = false) {
  const mine = ++asked;
  if (take) set({ status: "checking" });
  const reply = await call<OpenProject>("project_match_open").catch((): OpenProject => ({ status: "closed", project: null, live: false, restart: false }));
  if (mine !== asked) return;
  set({ status: reply.status, restart: reply.restart });
  if (!reply.project || !(take || state.source === null || state.source === "fl")) return;
  // FL open without a tempo to read is no reason to drop the one in use.
  if (!usable(reply.project.bpm) && usable(state.project?.bpm)) return;
  set({ source: "fl", live: reply.live, project: reply.project });
}

export function chooseProject(project: Project) {
  asked++; // an answer still on its way must not replace this choice
  set({ source: "file", live: false, project });
}

export function typeTempo(bpm: number | null) {
  asked++;
  // Typed over a project: its name and key no longer describe the number.
  set({ source: "typed", live: false, project: { name: "", bpm, key: null, modified: 0 } });
}

/** The search fields for the current choice; empty when there is no tempo to match. */
export function matchQuery(s: MatchState): Partial<Query> {
  if (!usable(s.project?.bpm)) return NO_MATCH;
  return {
    matchBpm: s.project.bpm,
    matchRange: s.range,
    matchHalfDouble: s.halfDouble,
    matchKey: (s.useKey && s.project.key) || undefined,
  };
}

export const NO_MATCH: Partial<Query> = { matchBpm: undefined, matchRange: undefined, matchHalfDouble: undefined, matchKey: undefined };

export const tempoLabel = (bpm: number) => `${Math.round(bpm * 10) / 10} BPM`;

/** For tests. */
export function resetMatch() {
  asked++;
  state = fresh();
}
