// The project the library is matched to: where its tempo came from, and how close
// a sound has to be. The match itself is part of the search query (matchBpm…), so
// lists, counts and "Reset filters" all follow it.
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useSyncExternalStore } from "react";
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
/** Ask FL Studio about its open project. A project the user chose is kept unless `take`.
    `files`: the user is using the match, so the app may open FL's folder (macOS asks them about it once). */
export async function askFl(take = false, files = take) {
  const mine = ++asked;
  if (take) set({ status: "checking" });
  const reply = await call<OpenProject>("project_match_open", { files }).catch((): OpenProject => ({ status: "closed", project: null, live: false, restart: false }));
  if (mine !== asked) return;
  set({ status: reply.status, restart: reply.restart, live: reply.live && (take || state.source === null || state.source === "fl") });
  if (!reply.project || !(take || state.source === null || state.source === "fl")) return;
  // FL open without a tempo to read is no reason to drop the one in use.
  if (!usable(reply.project.bpm) && usable(state.project?.bpm)) return;
  // Without the saved file there is no key; the one known for this project stays.
  const known = state.source === "fl" && state.project?.name === reply.project.name ? state.project.key : null;
  set({ source: "fl", live: reply.live, project: { ...reply.project, key: reply.project.key ?? known } });
}

/** What FL tells the moment its tempo or project changes; `name` is empty for a project never saved. */
export function heardFl({ bpm, name }: { bpm: number; name: string }) {
  set({ status: "open", restart: false });
  if (!usable(bpm) || (state.source !== null && state.source !== "fl")) return;
  const same = state.source === "fl" && state.project?.name === name;
  set({ source: "fl", live: true, project: same ? { ...state.project!, bpm } : { name, bpm, key: null, modified: 0 } });
  // The key of a saved project comes with the full answer.
  if (!same && name) void askFl();
}

/** How often FL is looked for: it says each tempo change itself, but not that it opened long ago or closed. */
const LOOK_MS = 8000;

/** Follows FL Studio for as long as the app is open, whatever page is shown. */
export function useFlTempo() {
  useEffect(() => {
    void askFl();
    const look = () => {
      if (document.hasFocus()) void askFl();
    };
    const timer = window.setInterval(look, LOOK_MS);
    window.addEventListener("focus", look);
    const heard = isTauri() ? listen<{ bpm: number; name: string }>("fl-tempo", (e) => heardFl(e.payload)) : undefined;
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", look);
      void heard?.then((stop) => stop());
    };
  }, []);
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
