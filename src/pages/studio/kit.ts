import { parseKey, type AiFilters } from "../../lib/search/aiSearch";
import type { Query } from "../../lib/types";

/** What a kit is built around: from a sentence or from the user's own track. */
export interface Brief {
  genre?: string;
  bpm?: number;
  keyRoot?: string;
  keyMode?: string;
}

/** One place in a kit. Tonal sounds follow the key; loops follow the tempo. */
export interface KitSlot {
  id: string;
  label: string;
  types: string[];
  tonal: boolean;
  loop: boolean;
}

export const SLOTS: KitSlot[] = [
  { id: "kick", label: "Kick", types: ["kick"], tonal: false, loop: false },
  { id: "snare", label: "Snare", types: ["snare"], tonal: false, loop: false },
  { id: "clap", label: "Clap", types: ["clap"], tonal: false, loop: false },
  { id: "hat", label: "Hi-hat", types: ["hi-hat"], tonal: false, loop: false },
  { id: "shaker", label: "Shaker", types: ["shaker"], tonal: false, loop: false },
  { id: "top", label: "Top loop", types: ["top loop"], tonal: false, loop: true },
  { id: "bass", label: "808 and bass", types: ["808"], tonal: true, loop: false },
  { id: "chord", label: "Chords", types: ["chord"], tonal: true, loop: true },
  { id: "lead", label: "Lead", types: ["lead"], tonal: true, loop: true },
  { id: "vocal", label: "Vocal chop", types: ["vocal chop"], tonal: true, loop: false },
];

/** Tempo window for loops: close enough to sit in the track without stretching much. */
export const BPM_RANGE = 3;

/** The brief the AI understood from a sentence. */
export function briefFromAi(f: AiFilters): Brief {
  const bpm = f.bpmMin != null && f.bpmMax != null ? Math.round((f.bpmMin + f.bpmMax) / 2) : (f.bpmMin ?? f.bpmMax ?? undefined);
  return { genre: f.genres[0] || undefined, bpm: bpm ?? undefined, ...parseKey(f.key) };
}

/** The brief from a track analysed on this computer ("A minor", 122.4). */
export function briefFromTrack(track: { bpm: number | null; key: string | null }, genre?: string): Brief {
  return { genre, bpm: track.bpm ? Math.round(track.bpm) : undefined, ...parseKey(track.key) };
}

/**
 * Searches to try for one slot, strictest first: every match, then without the
 * key, then without the genre, then the sound type alone.
 */
export function attempts(slot: KitSlot, brief: Brief): Partial<Query>[] {
  const base: Partial<Query> = { types: slot.types };
  const tempo: Partial<Query> = slot.loop && brief.bpm ? { bpmMin: brief.bpm - BPM_RANGE, bpmMax: brief.bpm + BPM_RANGE } : {};
  const key: Partial<Query> = slot.tonal && brief.keyRoot ? { keyRoot: brief.keyRoot, ...(brief.keyMode ? { keyMode: brief.keyMode } : {}) } : {};
  const genre: Partial<Query> = brief.genre ? { genre: brief.genre } : {};
  const list = [
    { ...base, ...genre, ...tempo, ...key },
    { ...base, ...genre, ...tempo },
    { ...base, ...tempo, ...key },
    { ...base, ...genre },
    base,
  ];
  const seen = new Set<string>();
  return list.filter((q) => {
    const id = JSON.stringify(q);
    if (seen.has(id)) return false;
    seen.add(id);
    return true;
  });
}

/** The query that finds sounds that sit with a track: its tempo, its key, loops first. */
export function matchQuery(brief: Brief): Partial<Query> {
  return {
    ...(brief.bpm ? { bpmMin: brief.bpm - BPM_RANGE, bpmMax: brief.bpm + BPM_RANGE } : {}),
    ...(brief.keyRoot ? { keyRoot: brief.keyRoot, ...(brief.keyMode ? { keyMode: brief.keyMode } : {}) } : {}),
  };
}

/** "122 BPM, A minor" */
export function describeBrief(brief: Brief) {
  return [brief.genre, brief.bpm ? `${brief.bpm} BPM` : "", brief.keyRoot ? `${brief.keyRoot}${brief.keyMode ? ` ${brief.keyMode}` : ""}` : ""].filter(Boolean).join(", ");
}
