/** Whole-phrase harmonisation. Port of tools/fl-chords/r9chords/harmonize.py. */
import type { Key } from "./key";
import type { Segment } from "./segment";
import { STYLE_NAMES, STYLES, bigrams, qualityBonus, type StyleName } from "./styles";
import {
  Chord,
  MAJOR_LIKE,
  MINOR_LIKE,
  NINTHS,
  SEVENTHS,
  TRIADS,
  chordPcs,
  compareTuples,
  isMinorFamily,
  isSubset,
  mod,
  role,
  scalePcs,
} from "./theory";

export const EXTENSIONS = ["auto", "triads", "7ths", "9ths"] as const;
export type Extensions = (typeof EXTENSIONS)[number];
const NINTH_FAMILY = new Set(["maj9", "9", "m9", "m11", "add9", "madd9"]);
const SEVENTH_FAMILY = new Set(["maj7", "7", "m7", "m7b5", "dim7", "mmaj7", "7sus4"]);

const BORROW: Record<string, [string, number][]> = {
  major: [["minor", 0.8], ["mixolydian", 0.6], ["dorian", 0.9]],
  lydian: [["major", 0.4], ["minor", 0.9]],
  mixolydian: [["major", 0.4], ["minor", 0.8]],
  minor: [["harmonic minor", 0.3], ["dorian", 0.6], ["phrygian", 0.8], ["major", 0.9]],
  "harmonic minor": [["minor", 0.2], ["dorian", 0.6], ["major", 0.9]],
  dorian: [["minor", 0.4], ["harmonic minor", 0.6], ["major", 0.9]],
  phrygian: [["minor", 0.4], ["harmonic minor", 0.6]],
};
const ROLE_BONUS = { root: 2.0, third: 1.1, seventh: 0.6, fifth: 0.5, ext: 0.2 };
const PEDAL_BONUS = { root: 0.8, fifth: 0.6, third: 0.4, seventh: 0.3, ext: 0.2 };
const ROOT_MOTION = [0.0, -0.1, 0.25, 0.2, 0.1, 0.6, -0.3, 0.2, 0.15, 0.2, 0.25, -0.1];
const FLOW: Record<string, number> = {
  "T,PD": 0.3, "PD,D": 0.4, "D,T": 0.5, "T,D": 0.1, "PD,T": 0.1, "PD,PD": 0.05, "D,PD": -0.3,
};
const MAJOR_FUNCTIONS: Record<number, string> = {
  0: "T", 9: "T", 4: "T", 3: "T", 5: "PD", 2: "PD", 8: "PD", 10: "PD", 1: "PD", 7: "D", 11: "D", 6: "D",
};
const MINOR_FUNCTIONS: Record<number, string> = {
  0: "T", 3: "T", 8: "PD", 5: "PD", 2: "PD", 1: "PD", 4: "PD", 9: "PD", 7: "D", 10: "D", 11: "D", 6: "D",
};
const CANDIDATES_PER_SLOT = 16;
const VARIATION_ROOT_COST = 0.3;
const VARIATION_CHORD_COST = 0.5;

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

export class Settings {
  style: StyleName;
  spice: number;
  mood: number;
  extensions: Extensions;
  variation: number;
  /** Lock to key: only chords built from the song's scale (never out of key). */
  strictKey: boolean;
  constructor(style: string = STYLE_NAMES[1], spice = 0.25, mood = 0.0, extensions: string = "auto", variation = 0, strictKey = false) {
    this.strictKey = !!strictKey;
    this.style = (STYLE_NAMES as readonly string[]).includes(style) ? (style as StyleName) : STYLE_NAMES[1];
    this.spice = clamp(Number(spice), 0, 1);
    this.mood = clamp(Number(mood), -1, 1);
    this.extensions = (EXTENSIONS as readonly string[]).includes(extensions) ? (extensions as Extensions) : "auto";
    this.variation = Math.max(0, Math.trunc(variation));
    if (STYLES[this.style].basic) {
      // Basic never leaves the key, whatever the other settings say.
      this.strictKey = true;
      this.spice = 0;
      this.extensions = "auto";
    }
  }
}

export function allowedQualities(settings: Settings): string[] {
  const style = STYLES[settings.style];
  if (settings.extensions === "triads") return TRIADS;
  if (settings.extensions === "7ths") return SEVENTHS;
  if (settings.extensions === "9ths") return NINTHS;
  if (style.basic) return ["maj", "min"];
  const chosen = style.quality.filter(([, bonus]) => bonus > -0.45).map(([q]) => q);
  if (!chosen.includes("dim") && !chosen.includes("m7b5")) {
    chosen.push(chosen.some((q) => SEVENTH_FAMILY.has(q)) ? "m7b5" : "dim");
  }
  return chosen;
}

export function functionOf(chord: Chord, key: Key): string {
  if (chord.source === "secondary" || chord.source === "sub" || chord.source === "pass") return "D";
  const table = isMinorFamily(key.mode) ? MINOR_FUNCTIONS : MAJOR_FUNCTIONS;
  return table[mod(chord.root - key.tonic, 12)];
}

const BASIC_DEGREES = [0, 5, 7]; // I, IV, V
const BASIC_ROOT_BONUS = 0.75; // Basic: the bass note as the chord's root
const sorted = (s: Set<number>) => [...s].sort((a, b) => a - b);

export function universe(key: Key, settings: Settings): Chord[] {
  const scale = scalePcs(key.tonic, key.mode);
  const qualities = allowedQualities(settings);
  const spice = settings.spice;
  const chords = new Map<string, Chord>();
  const add = (chord: Chord) => {
    const known = chords.get(chord.key);
    if (!known || chord.penalty < known.penalty) chords.set(chord.key, chord);
  };
  for (const root of sorted(scale)) {
    for (const q of qualities) if (isSubset(chordPcs(root, q), scale)) add(new Chord(root, q, "diatonic"));
  }
  if (STYLES[settings.style].basic) {
    // The three main chords only: I, IV and V (every scale note is in one).
    const main = [...chords.values()].filter((c) => BASIC_DEGREES.includes((((c.root - key.tonic) % 12) + 12) % 12));
    return main.length ? main : [...chords.values()];
  }
  if (settings.strictKey) return [...chords.values()];
  for (const [mode, cost] of BORROW[key.mode] ?? []) {
    const other = scalePcs(key.tonic, mode);
    const penalty = cost * (1.6 - 1.4 * spice);
    for (const root of sorted(other)) {
      for (const q of qualities) {
        const pcs = chordPcs(root, q);
        if (isSubset(pcs, other) && !isSubset(pcs, scale)) add(new Chord(root, q, "borrowed", null, penalty));
      }
    }
  }
  const targets = sorted(scale).filter(
    (r) => r !== key.tonic && (isSubset(chordPcs(r, "maj"), scale) || isSubset(chordPcs(r, "min"), scale)),
  );
  const triads = settings.extensions === "triads";
  const addNew = (chord: Chord) => {
    if (!chords.has(chord.key)) chords.set(chord.key, chord);
  };
  if (spice >= 0.3) {
    for (const r of targets) addNew(new Chord(mod(r + 7, 12), triads ? "maj" : "7", "secondary", r, 1.8 * (1 - spice) + 0.3));
  }
  if (spice >= 0.5) {
    for (const r of targets) addNew(new Chord(mod(r - 1, 12), triads ? "dim" : "dim7", "pass", r, 1.6 * (1 - spice) + 0.3));
  }
  if (spice >= 0.65) {
    for (const r of [key.tonic, ...targets]) addNew(new Chord(mod(r + 1, 12), triads ? "maj" : "7", "sub", r, 2.0 * (1 - spice) + 0.4));
  }
  return [...chords.values()];
}

export function localScore(segment: Segment, chord: Chord, settings: Settings, last = false): number {
  const style = STYLES[settings.style];
  const r = role(mod(segment.anchor - chord.root, 12), chord.quality);
  let score = r === null ? (segment.pedal ? -0.2 : -3.0) : (segment.pedal ? PEDAL_BONUS : ROLE_BONUS)[r];
  const total = segment.total || 1.0;
  for (const [pc, weight] of segment.weights) {
    if (pc === segment.anchor) continue;
    const share = weight / total;
    score += chord.pcs.has(pc) ? 0.4 * share : -1.2 * share;
  }
  score -= chord.penalty;
  score += qualityBonus(style, chord.quality) ?? -0.6;
  if (settings.extensions === "9ths" && NINTH_FAMILY.has(chord.quality)) score += 0.4;
  if (MAJOR_LIKE.has(chord.quality)) score += 0.25 * settings.mood;
  else if (MINOR_LIKE.has(chord.quality)) score -= 0.25 * settings.mood;
  if (last && chord.target !== null) score -= 0.8;
  return score;
}

type Transition = (a: Chord, b: Chord, pedal: boolean) => number;

function makeTransitions(key: Key, settings: Settings): Transition {
  const style = STYLES[settings.style];
  const pairs = bigrams(style, isMinorFamily(key.mode));
  const memo = new Map<string, number>();
  return (a, b, pedal) => {
    const memoKey = `${a.key}|${a.source}|${b.key}|${b.source}|${pedal}`;
    const cached = memo.get(memoKey);
    if (cached !== undefined) return cached;
    let score: number;
    if (a.key === b.key) score = -(pedal ? 1.0 : 0.25);
    else {
      score = ROOT_MOTION[mod(b.root - a.root, 12)];
      const fa = functionOf(a, key);
      const fb = functionOf(b, key);
      let flow = FLOW[`${fa},${fb}`] ?? 0.0;
      if (fa === "D" && fb === "PD" && style.retro) flow = 0.0;
      score += flow;
      if (a.target !== null) score += b.root === a.target ? 1.0 : -1.0;
      if (pairs.has(`${mod(a.root - key.tonic, 12)},${mod(b.root - key.tonic, 12)}`)) score += 0.35;
    }
    memo.set(memoKey, score);
    return score;
  };
}

type Slot = [number, Chord][];
const bySlotOrder = (a: [number, Chord], b: [number, Chord]) =>
  compareTuples([-a[0], a[1].root, a[1].quality], [-b[0], b[1].root, b[1].quality]);

/** Basic: of a major key and its relative minor (the same notes), the one
 *  whose I, IV and V have the bass notes as roots most often (Bm G D A is
 *  vi IV I V in D major, not i of B minor). A key you set yourself stays. */
export function basicKey(segments: Segment[], key: Key): Key {
  if (key.source === "user" || key.source === "fl" || (key.mode !== "major" && key.mode !== "minor")) return key;
  const other: Key =
    key.mode === "major"
      ? { ...key, tonic: (key.tonic + 9) % 12, mode: "minor" }
      : { ...key, tonic: (key.tonic + 3) % 12, mode: "major" };
  const fit = (k: Key) =>
    segments.reduce((sum, seg) => sum + (BASIC_DEGREES.includes((((seg.anchor - k.tonic) % 12) + 12) % 12) ? seg.end - seg.start : 0), 0);
  return fit(other) > fit(key) ? other : key;
}

export function candidates(segments: Segment[], key: Key, settings: Settings): Slot[] {
  const pool = universe(key, settings);
  const last = segments.length - 1;
  return segments.map((seg, i) => {
    let scored: Slot = pool.map((chord) => {
      let score = localScore(seg, chord, settings, i === last);
      if ((i === 0 || i === last) && chord.root === key.tonic && chord.source === "diatonic") score += 0.2;
      return [score, chord];
    });
    if (STYLES[settings.style].basic) {
      // Basic: the bass note must be one of the chord's notes when it can be.
      const holds = scored.filter(([, c]) => chordPcs(c.root, c.quality).has(((seg.anchor % 12) + 12) % 12));
      if (holds.length) scored = holds;
      // and best on the chord's root (dance chords sit on the bass).
      const bassPc = ((seg.anchor % 12) + 12) % 12;
      scored = scored.map(([s, c]) => [s + (c.root === bassPc ? BASIC_ROOT_BONUS : 0), c]);
    }
    scored.sort(bySlotOrder);
    return scored.slice(0, CANDIDATES_PER_SLOT);
  });
}

type Entry = [number, number, number]; // score, -prev index, -prev rank
const largest = (items: Entry[], k: number) => items.sort((a, b) => compareTuples(b, a)).slice(0, k);

export function kbest(slots: Slot[], segments: Segment[], transition: Transition, k: number): [number, Chord[]][] {
  if (!slots.length) return [];
  const history: Entry[][][] = [slots[0].map(([local]) => [[local, 1, 1]])];
  for (let t = 1; t < slots.length; t++) {
    const prevSlot = slots[t - 1];
    const prevBeams = history[t - 1];
    const pedal = segments[t].pedal;
    history.push(
      slots[t].map(([local, chord]) => {
        const options: Entry[] = [];
        prevSlot.forEach(([, prevChord], i) => {
          const step = transition(prevChord, chord, pedal) + local;
          prevBeams[i].forEach((beam, rank) => options.push([beam[0] + step, -i, -rank]));
        });
        return largest(options, k);
      }),
    );
  }
  const finals: Entry[] = [];
  history[history.length - 1].forEach((beam, j) => beam.forEach((entry, rank) => finals.push([entry[0], -j, -rank])));
  return largest(finals, k).map(([score, nj, nrank]) => {
    let j = -nj;
    let rank = -nrank;
    const chords: Chord[] = [];
    for (let t = slots.length - 1; t >= 0; t--) {
      chords.push(slots[t][j][1]);
      const entry = history[t][j][rank];
      j = -entry[1];
      rank = -entry[2];
    }
    chords.reverse();
    return [score, chords];
  });
}

export function harmonize(segments: Segment[], key: Key, settings: Settings): Chord[] {
  if (!segments.length) return [];
  const slots = candidates(segments, key, settings);
  const transition = makeTransitions(key, settings);
  const usedRoots = slots.map(() => new Map<number, number>());
  const usedChords = slots.map(() => new Map<string, number>());
  let path: Chord[] = [];
  for (let v = 0; v <= settings.variation; v++) {
    const adjusted: Slot[] = slots.map((slot, t) => {
      const rescored: Slot = slot.map(([score, c]) => [
        score - VARIATION_ROOT_COST * (usedRoots[t].get(c.root) ?? 0) - VARIATION_CHORD_COST * (usedChords[t].get(c.key) ?? 0),
        c,
      ]);
      rescored.sort(bySlotOrder);
      return rescored;
    });
    path = kbest(adjusted, segments, transition, 1)[0][1];
    path.forEach((chord, t) => {
      usedRoots[t].set(chord.root, (usedRoots[t].get(chord.root) ?? 0) + 1);
      usedChords[t].set(chord.key, (usedChords[t].get(chord.key) ?? 0) + 1);
    });
  }
  return path;
}
