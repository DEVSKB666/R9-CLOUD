import type { Query } from "../types";
import { extractSoundWords } from "./soundTypes";

/** Filters understood from free text; only explicit patterns are recognised. */
export type SmartFilters = Partial<Pick<Query, "bpmMin" | "bpmMax" | "keyRoot" | "keyMode" | "kind" | "types">> & {
  /** A typed genre: sounds of that genre, or whose name, pack or tags carry the words. */
  textGenre?: string;
  textGenrePhrase?: string;
};

const FLATS: Record<string, string> = { DB: "C#", EB: "D#", GB: "F#", AB: "G#", BB: "A#" };

function normaliseRoot(raw: string) {
  const up = raw.toUpperCase().replace("♯", "#").replace("♭", "B");
  if (FLATS[up]) return FLATS[up];
  return up.length === 2 && up[1] === "#" ? up : up[0];
}

/**
 * Parse natural search like "dark 808 140 bpm F minor loops" into filters plus
 * the remaining text ("dark 808"). Deliberately conservative: a key needs an
 * explicit mode ("F minor", "F#m", "Am", "C maj") and a tempo needs "bpm".
 */
export function parseSmartQuery(input: string): { text: string; filters: SmartFilters; recognised: string[] } {
  let text = ` ${input} `;
  const filters: SmartFilters = {};
  const recognised: string[] = [];
  const take = (re: RegExp, apply: (m: RegExpMatchArray) => string | null) => {
    const match = text.match(re);
    if (!match) return;
    const label = apply(match);
    if (label) {
      recognised.push(label);
      text = text.replace(match[0], " ");
    }
  };
  // Tempo range: "120-130 bpm", "120 to 130bpm"
  take(/\s(\d{2,3})\s*(?:-|–|to)\s*(\d{2,3})\s*bpm\b/i, (m) => {
    const [a, b] = [Number(m[1]), Number(m[2])].sort((x, y) => x - y);
    if (a < 40 || b > 300) return null;
    filters.bpmMin = a;
    filters.bpmMax = b;
    return `${a}–${b} BPM`;
  });
  // Single tempo: "140 bpm", "bpm 140", "140bpm" → ±3 BPM window
  if (filters.bpmMin === undefined)
    take(/\s(?:(\d{2,3})\s*bpm|bpm\s*(\d{2,3}))\b/i, (m) => {
      const bpm = Number(m[1] ?? m[2]);
      if (bpm < 40 || bpm > 300) return null;
      filters.bpmMin = bpm - 3;
      filters.bpmMax = bpm + 3;
      return `${bpm} BPM`;
    });
  // Key with explicit mode: "F minor", "F# maj", "Bb min", "Am", "C#m"
  take(/\s([A-Ga-g](?:#|b|♯|♭)?)\s*(major|minor|maj|min|m)(?=\s)/, (m) => {
    const mode = /^maj/i.test(m[2]) ? "major" : m[2] === "M" ? "major" : "minor";
    if (m[2] === "m" || /^min/i.test(m[2]) || /^maj/i.test(m[2]) || m[2] === "M") {
      filters.keyRoot = normaliseRoot(m[1]);
      filters.keyMode = mode;
      return `${filters.keyRoot} ${mode}`;
    }
    return null;
  });
  take(/\s(loops?)\b/i, () => { filters.kind = "Loop"; return "Loops"; });
  if (!filters.kind) take(/\s(one[\s-]?shots?)\b/i, () => { filters.kind = "One-shot"; return "One-shots"; });
  // Sound types and genre ("808", "vocal chop", "future bass"), same vocabulary as the filters.
  const words = extractSoundWords(text);
  if (words.types.length) filters.types = words.types;
  // Not a hard genre filter: a sound with a missing or wrong genre whose pack is
  // called "... House ..." must still be found when someone types "house".
  if (words.genre) {
    filters.textGenre = words.genre;
    filters.textGenrePhrase = words.genrePhrase;
  }
  recognised.push(...words.recognised);
  return { text: words.text, filters, recognised };
}
