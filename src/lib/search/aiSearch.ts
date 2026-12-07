import { useSyncExternalStore } from "react";
import { remote } from "../api";
import type { Query } from "../types";

/** Filters the server's AI understood from a sentence. Already checked against the catalog's vocabulary. */
export interface AiFilters {
  genres: string[];
  types: string[];
  instruments: string[];
  bpmMin: number | null;
  bpmMax: number | null;
  key: string | null;
  text: string;
}

/** One chip the user can remove. */
export interface AiChip {
  id: "genre" | "instrument" | "types" | "bpm" | "key";
  label: string;
}

const ROOTS: Record<string, string> = { DB: "C#", EB: "D#", GB: "F#", AB: "G#", BB: "A#" };

/** "A minor" → { keyRoot: "A", keyMode: "minor" }; "F#" → { keyRoot: "F#" }. */
export function parseKey(key: string | null): Pick<Query, "keyRoot" | "keyMode"> {
  const m = key?.trim().match(/^([A-Ga-g])([#b♯♭]?)\s*(m|min|minor|maj|major)?$/i);
  if (!m) return {};
  const raw = (m[1]!.toUpperCase() + (m[2] ?? "").replace("♯", "#").replace("♭", "b")).toUpperCase();
  const root = ROOTS[raw] ?? raw.replace("B", "b").replace(/^(.)b$/, "$1b");
  const mode = m[3] ? (/^maj/i.test(m[3]) ? "major" : "minor") : undefined;
  return { keyRoot: root.length === 2 && root[1] === "b" ? (ROOTS[root.toUpperCase()] ?? root) : root, ...(mode ? { keyMode: mode } : {}) };
}

/** The catalog query for the AI's filters; anything the AI left out stays unset. */
export function toQuery(f: AiFilters): Partial<Query> {
  return {
    genre: f.genres[0] || undefined,
    instrument: f.instruments[0] || undefined,
    types: f.types.length ? f.types : undefined,
    bpmMin: f.bpmMin ?? undefined,
    bpmMax: f.bpmMax ?? undefined,
    ...parseKey(f.key),
  };
}

export function chips(f: AiFilters): AiChip[] {
  const out: AiChip[] = [];
  if (f.genres[0]) out.push({ id: "genre", label: f.genres[0] });
  if (f.instruments[0]) out.push({ id: "instrument", label: f.instruments[0] });
  if (f.types.length) out.push({ id: "types", label: f.types.join(", ") });
  if (f.bpmMin != null || f.bpmMax != null) out.push({ id: "bpm", label: f.bpmMin === f.bpmMax || f.bpmMax == null ? `${f.bpmMin ?? f.bpmMax} BPM` : `${f.bpmMin ?? ""}–${f.bpmMax} BPM` });
  if (f.key) out.push({ id: "key", label: f.key });
  return out;
}

/** What to clear in the query when a chip is removed. */
export function clearChip(id: AiChip["id"]): Partial<Query> {
  switch (id) {
    case "genre":
      return { genre: undefined };
    case "instrument":
      return { instrument: undefined };
    case "types":
      return { types: undefined };
    case "bpm":
      return { bpmMin: undefined, bpmMax: undefined };
    case "key":
      return { keyRoot: undefined, keyMode: undefined, key: undefined };
  }
}

/** A sentence is worth asking the AI about: several words, not just a sound name. */
export function looksLikeSentence(text: string) {
  return text.trim().split(/\s+/).filter(Boolean).length >= 3;
}

export async function askAi(text: string): Promise<AiFilters> {
  const r = await remote<{ filters: AiFilters }>("POST", "/v1/ai/search", { text: text.trim().slice(0, 200) });
  return r.filters;
}

/* The last AI search, for the chips under the search box. */
let last: { sentence: string; filters: AiFilters; removed: AiChip["id"][] } | null = null;
const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());

export function setAiResult(value: typeof last) {
  last = value;
  emit();
}

export function removeAiChip(id: AiChip["id"]) {
  if (!last) return;
  last = { ...last, removed: [...last.removed, id] };
  emit();
}

export function useAiResult() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => last,
    () => null,
  );
}
