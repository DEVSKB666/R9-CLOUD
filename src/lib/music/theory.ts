/**
 * Exact music theory for the assistant: keys, the Camelot wheel, chords and
 * tempo arithmetic. Everything here is computed, never looked up or guessed,
 * so an answer built from it is right by construction. Note names and scales
 * come from the chord engine (`../chords/theory`), which the FL Studio script
 * also follows.
 */
import { QUALITIES, SCALES, mod, pcName, usesFlats } from "../chords/theory";

export type Mode = keyof typeof SCALES;
export interface MusicKey {
  tonic: number;
  mode: Mode;
}

const LETTERS: Record<string, number> = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const MODE_WORDS: Record<string, Mode> = {
  "": "major", maj: "major", major: "major", ionian: "major",
  m: "minor", min: "minor", minor: "minor", aeolian: "minor",
  dorian: "dorian", phrygian: "phrygian", lydian: "lydian", mixolydian: "mixolydian",
  "harmonic minor": "harmonic minor", "harm minor": "harmonic minor",
};

/** A note name ("F#", "Bb", "e") to its pitch class, or null. */
export function notePc(name: string): number | null {
  const m = name.trim().match(/^([A-Ga-g])([#♯b♭]*)$/);
  if (!m) return null;
  let pc = LETTERS[m[1]!.toUpperCase()]!;
  for (const c of m[2] ?? "") pc += c === "#" || c === "♯" ? 1 : -1;
  return mod(pc, 12);
}

/** "A minor", "F#m", "Bb major", "8A" (Camelot) and similar, or null when it is not a key. */
export function parseMusicKey(text: string): MusicKey | null {
  const raw = text.trim();
  const camelot = raw.match(/^(1[0-2]|[1-9])\s*([ABab])$/);
  if (camelot) return fromCamelot(Number(camelot[1]), camelot[2]!.toUpperCase() as "A" | "B");
  const m = raw.match(/^([A-Ga-g][#♯b♭]?)\s*(.*)$/);
  if (!m) return null;
  const tonic = notePc(m[1]!);
  const word = (m[2] ?? "").trim().toLowerCase().replace(/\s+/g, " ");
  const mode = MODE_WORDS[word];
  return tonic === null || !mode ? null : { tonic, mode };
}

export function keyLabel(key: MusicKey): string {
  return `${pcName(key.tonic, usesFlats(key.tonic, key.mode))} ${key.mode}`;
}

/** The notes of the key's scale, spelled the way the key is written. */
export function scaleNotes(key: MusicKey): string[] {
  const flats = usesFlats(key.tonic, key.mode);
  return SCALES[key.mode]!.map((step) => pcName(key.tonic + step, flats));
}

// ------------------------------------------------------------------ Camelot

/** Camelot number of each major key's tonic (8B = C major); minor keys share it with their relative major. */
const MAJOR_NUMBER = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];
export interface Camelot {
  number: number;
  letter: "A" | "B";
}

/** Camelot code of a major or minor key; other modes have none. */
export function camelot(key: MusicKey): Camelot | null {
  if (key.mode === "major") return { number: MAJOR_NUMBER[key.tonic]!, letter: "B" };
  if (key.mode === "minor") return { number: MAJOR_NUMBER[mod(key.tonic + 3, 12)]!, letter: "A" };
  return null;
}

export const camelotLabel = (c: Camelot) => `${c.number}${c.letter}`;

export function fromCamelot(number: number, letter: "A" | "B"): MusicKey | null {
  if (!Number.isInteger(number) || number < 1 || number > 12) return null;
  const major = MAJOR_NUMBER.indexOf(number);
  return letter === "B" ? { tonic: major, mode: "major" } : { tonic: mod(major - 3, 12), mode: "minor" };
}

export interface Neighbour {
  key: MusicKey;
  code: string;
  /** How it relates: the same key, one step round the wheel, or the relative major/minor. */
  move: "same" | "up" | "down" | "relative";
}

/** Keys that mix with this one on the Camelot wheel: ±1 on the wheel and the relative key. */
export function compatibleKeys(key: MusicKey): Neighbour[] {
  const c = camelot(key);
  if (!c) return [];
  const step = (n: number) => mod(c.number - 1 + n, 12) + 1;
  const list: [number, "A" | "B", Neighbour["move"]][] = [
    [c.number, c.letter, "same"],
    [step(-1), c.letter, "down"],
    [step(1), c.letter, "up"],
    [c.number, c.letter === "A" ? "B" : "A", "relative"],
  ];
  return list.map(([n, l, move]) => ({ key: fromCamelot(n, l)!, code: `${n}${l}`, move }));
}

export function relativeKey(key: MusicKey): MusicKey | null {
  if (key.mode === "major") return { tonic: mod(key.tonic + 9, 12), mode: "minor" };
  if (key.mode === "minor") return { tonic: mod(key.tonic + 3, 12), mode: "major" };
  return null;
}

export function parallelKey(key: MusicKey): MusicKey | null {
  if (key.mode === "major") return { tonic: key.tonic, mode: "minor" };
  if (key.mode === "minor") return { tonic: key.tonic, mode: "major" };
  return null;
}

// ------------------------------------------------------------------- chords

const ROMAN = ["I", "II", "III", "IV", "V", "VI", "VII"];

export interface ScaleChord {
  degree: string;
  name: string;
  root: number;
  quality: string;
}

/** The seven chords built on the scale, as triads or as sevenths. */
export function diatonicChords(key: MusicKey, sevenths = false): ScaleChord[] {
  const steps = SCALES[key.mode]!;
  const flats = usesFlats(key.tonic, key.mode);
  return steps.map((_, i) => {
    const at = (n: number) => mod(steps[(i + n) % 7]! - steps[i]!, 12);
    const third = at(2), fifth = at(4), seventh = at(6);
    let quality: string;
    if (third === 4 && fifth === 7) quality = sevenths ? (seventh === 11 ? "maj7" : "7") : "maj";
    else if (third === 3 && fifth === 7) quality = sevenths ? (seventh === 10 ? "m7" : "mmaj7") : "min";
    else if (third === 3 && fifth === 6) quality = sevenths ? (seventh === 10 ? "m7b5" : "dim7") : "dim";
    else quality = sevenths ? "7" : "aug";
    const minorish = third === 3;
    let degree = minorish ? ROMAN[i]!.toLowerCase() : ROMAN[i]!;
    if (quality === "dim" || quality === "dim7") degree += "°";
    if (quality === "m7b5") degree += "ø";
    if (quality === "aug") degree += "+";
    const root = mod(key.tonic + steps[i]!, 12);
    return { degree, name: pcName(root, flats) + QUALITIES[quality]![1], root, quality };
  });
}

const QUALITY_WORDS: [RegExp, string][] = [
  [/^(maj7|M7|Δ7?|major7)$/, "maj7"], [/^(m7b5|ø7?|min7b5)$/, "m7b5"], [/^(dim7|°7)$/, "dim7"],
  [/^(m\(?maj7\)?|mmaj7|mM7)$/, "mmaj7"], [/^(m7|min7|-7)$/, "m7"], [/^7sus4$/, "7sus4"],
  [/^(maj9|M9)$/, "maj9"], [/^(m9|min9|-9)$/, "m9"], [/^m11$/, "m11"], [/^9$/, "9"], [/^7$/, "7"],
  [/^(m6|min6)$/, "m6"], [/^6$/, "6"], [/^(madd9|m\(add9\))$/, "madd9"], [/^add9$/, "add9"],
  [/^sus2$/, "sus2"], [/^sus4?$/, "sus4"], [/^(dim|°)$/, "dim"], [/^(aug|\+)$/, "aug"],
  [/^(m|min|-)$/, "min"], [/^(maj|M)?$/, "maj"],
];

export interface ChordFacts {
  name: string;
  root: number;
  quality: string;
  bass: number | null;
  notes: string[];
  /** Interval names from the root, in chord-tone order. */
  intervals: string[];
}

const INTERVAL_NAMES = ["1", "b2", "2", "b3", "3", "4", "b5", "5", "#5", "6", "b7", "7"];

/** "Am7", "F#m7b5", "Cmaj7/E" to its notes, or null when it is not a chord this app knows. */
export function chordFacts(symbol: string): ChordFacts | null {
  const m = symbol.trim().match(/^([A-Ga-g][#♯b♭]?)([^/]*)(?:\/([A-Ga-g][#♯b♭]?))?$/);
  if (!m) return null;
  const root = notePc(m[1]!);
  const quality = QUALITY_WORDS.find(([re]) => re.test(m[2]!.trim()))?.[1];
  if (root === null || !quality) return null;
  const bass = m[3] ? notePc(m[3]) : null;
  const flats = /b|♭/.test(m[1]!.slice(1)) || (bass !== null && /b|♭/.test(m[3]!.slice(1)));
  const tones = QUALITIES[quality]![0];
  return {
    name: pcName(root, flats) + QUALITIES[quality]![1] + (bass !== null && bass !== root ? `/${pcName(bass, flats)}` : ""),
    root,
    quality,
    bass: bass !== null && bass !== root ? bass : null,
    notes: tones.map((i) => pcName(root + i, flats)),
    intervals: tones.map((i) => (i === 2 && tones.includes(10) ? "9" : i === 5 && quality === "m11" ? "11" : INTERVAL_NAMES[i]!)),
  };
}

/** A chord moved by `semitones`, spelled with sharps or flats as asked. */
export function transposeChord(symbol: string, semitones: number, flats = false): string | null {
  const facts = chordFacts(symbol);
  if (!facts) return null;
  const root = pcName(facts.root + semitones, flats);
  const bass = facts.bass === null ? "" : `/${pcName(facts.bass + semitones, flats)}`;
  return root + QUALITIES[facts.quality]![1] + bass;
}

/** Semitones from one key's tonic to another's, the short way round (-5..6). */
export function semitonesBetween(from: MusicKey, to: MusicKey): number {
  const up = mod(to.tonic - from.tonic, 12);
  return up > 6 ? up - 12 : up;
}

// -------------------------------------------------------------------- tempo

const round = (n: number, places: number) => Math.round(n * 10 ** places) / 10 ** places;

/** Note lengths the delay table lists, as fractions of a whole note. */
export const NOTE_VALUES: [label: string, wholes: number][] = [
  ["1/1", 1], ["1/2", 1 / 2], ["1/4", 1 / 4], ["1/8", 1 / 8], ["1/16", 1 / 16], ["1/32", 1 / 32],
];

export interface DelayRow {
  note: string;
  straight: number;
  dotted: number;
  triplet: number;
}

/** Milliseconds of each note length at `bpm` (a quarter note is one beat). */
export function delayTable(bpm: number): DelayRow[] {
  const quarter = 60000 / bpm;
  return NOTE_VALUES.map(([note, wholes]) => {
    const ms = quarter * wholes * 4;
    return { note, straight: round(ms, 2), dotted: round(ms * 1.5, 2), triplet: round((ms * 2) / 3, 2) };
  });
}

export interface TempoFacts {
  bpm: number;
  half: number;
  double: number;
  beatMs: number;
  barSeconds: number;
  /** Frequency of one beat, for LFOs synced by rate. */
  beatHz: number;
}

/** Bars are 4/4. */
export function tempoFacts(bpm: number): TempoFacts {
  return { bpm, half: round(bpm / 2, 2), double: round(bpm * 2, 2), beatMs: round(60000 / bpm, 2), barSeconds: round(240 / bpm, 3), beatHz: round(bpm / 60, 3) };
}

export interface Stretch {
  from: number;
  to: number;
  /** Change of speed, e.g. +4.17 means 4.17 % faster. */
  percent: number;
  /** The pitch change if the sound is sped up like a record (no time-stretching). */
  semitones: number;
  /** New length of a sound that lasted `seconds`. */
  ratio: number;
}

export function stretch(from: number, to: number): Stretch {
  const ratio = to / from;
  return { from, to, percent: round((ratio - 1) * 100, 2), semitones: round(12 * Math.log2(ratio), 2), ratio: round(1 / ratio, 4) };
}

/** Bars of 4/4 in `seconds` at `bpm`. */
export const barsIn = (seconds: number, bpm: number) => round((seconds * bpm) / 240, 2);

/** A tempo the app can work with: 20-400 BPM. */
export const validBpm = (bpm: unknown): bpm is number => typeof bpm === "number" && Number.isFinite(bpm) && bpm >= 20 && bpm <= 400;
