/**
 * A song's chord chart (from R9's chord AI) laid on its beats: bars, chord
 * names, and the chords in beats for FL Studio.
 */
import type { KnownChord } from "../../../lib/chords/engine";
import { chordPcs, pcName, QUALITIES, scalePcs, usesFlats } from "../../../lib/chords/theory";

/** Another chord a span could be. */
export interface Guess {
  label: string;
  root: number | null;
  quality: string | null;
  bass: number | null;
}

/** One chord span as the Rust side saves it (seconds). */
export interface ChordSpan {
  start: number;
  end: number;
  label: string;
  root: number | null;
  quality: string | null;
  bass: number | null;
  /** Share of the span where the model, free of the key, hears this chord. */
  confidence?: number;
  /** What the model hears most there when free of the key (another chord). */
  heard?: Guess | null;
  /** The next likeliest chords in the key. */
  options?: Guess[];
}

/** Beat k at offset + k * 60 / bpm; bars start where k % perBar == 0. */
export interface Grid {
  bpm: number;
  offset: number;
  perBar: number;
  /** False when the tempo moves: the chart follows the detected beats. */
  steady: boolean;
}

export interface Transcript {
  duration: number;
  bpm: number;
  beats: number[];
  downbeats: number[];
  chords: ChordSpan[];
  grid?: Grid | null;
  key?: { tonic: number; minor: boolean } | null;
  /** The notes the song plays (seconds), from its separated parts. */
  played?: { keys: PlayedNote[]; bass: PlayedNote[] } | null;
}

export interface PlayedNote {
  start: number;
  end: number;
  pitch: number;
  velocity: number;
}

/** [start, length, MIDI pitch, velocity 0..1], in beats as FL takes them. */
export type FlNote = [number, number, number, number];

export function hasPlayed(transcript: Transcript): boolean {
  return !!transcript.played && (transcript.played.keys.length > 0 || transcript.played.bass.length > 0);
}

export interface Chart {
  title: string;
  source: string;
  created: string;
  edited: boolean;
  transcript: Transcript;
  file: string;
}

/** The qualities the chart editor offers, most common first. */
export const EDIT_QUALITIES = ["maj", "min", "7", "maj7", "m7", "sus4", "sus2", "dim", "aug", "9", "m9", "maj9", "m7b5", "dim7", "7sus4"];

const median = (values: number[]) => {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)];
};

/** Seconds per beat (median gap), 0.5 s when the song has no beats. */
export function beatLength(beats: number[]): number {
  const gaps = beats.slice(1).map((b, i) => b - beats[i]).filter((g) => g > 0);
  return median(gaps) || 0.5;
}

/** The detected beats with the ones a quiet stretch (a breakdown) left out
 *  put back, evenly, so every beat counts. */
export function fillBeats(beats: number[]): number[] {
  const step = beatLength(beats);
  const out: number[] = [];
  beats.forEach((b, i) => {
    const prev = beats[i - 1];
    if (prev != null) {
      const missing = Math.round((b - prev) / step) - 1;
      for (let k = 1; k <= missing; k++) out.push(prev + ((b - prev) * k) / (missing + 1));
    }
    out.push(b);
  });
  return out;
}

/** A time in beats (0 = the first beat), straight between detected beats and
 *  at the median tempo before the first and after the last. */
export function beatAt(seconds: number, beats: number[]): number {
  const step = beatLength(beats);
  if (beats.length < 2) return (seconds - (beats[0] ?? 0)) / step;
  if (seconds <= beats[0]) return (seconds - beats[0]) / step;
  const last = beats.length - 1;
  if (seconds >= beats[last]) return last + (seconds - beats[last]) / step;
  let lo = 0;
  let hi = last;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (beats[mid] <= seconds) lo = mid;
    else hi = mid;
  }
  return lo + (seconds - beats[lo]) / (beats[lo + 1] - beats[lo]);
}

/** The inverse of beatAt. */
export function secondsAt(beat: number, beats: number[]): number {
  const step = beatLength(beats);
  if (beats.length < 2) return (beats[0] ?? 0) + beat * step;
  if (beat <= 0) return beats[0] + beat * step;
  const last = beats.length - 1;
  if (beat >= last) return beats[last] + (beat - last) * step;
  const i = Math.floor(beat);
  return beats[i] + (beat - i) * (beats[i + 1] - beats[i]);
}

/** Beats per bar from the downbeats (3 or 4), and where the first bar starts (in beats). */
export function meter(transcript: Transcript): { perBar: number; first: number } {
  const { beats, downbeats } = transcript;
  const at = downbeats.map((d) => Math.round(beatAt(d, beats)));
  const gaps = at.slice(1).map((b, i) => b - at[i]).filter((g) => g >= 2 && g <= 6);
  const perBar = median(gaps) === 3 ? 3 : 4;
  // The downbeat phase most downbeats agree with.
  const votes = new Map<number, number>();
  for (const b of at) votes.set(((b % perBar) + perBar) % perBar, (votes.get(((b % perBar) + perBar) % perBar) ?? 0) + 1);
  let phase = 0;
  let best = -1;
  for (const [p, n] of votes) if (n > best) [phase, best] = [p, n];
  return { perBar, first: phase === 0 ? 0 : phase - perBar };
}

/** Seconds and beats both ways, the bars' length and where bar 1 starts
 *  (in beats): on the steady grid when the song has one, else on its beats. */
export interface Timeline {
  beatAt: (seconds: number) => number;
  secondsAt: (beat: number) => number;
  perBar: number;
  first: number;
  /** The beat that is the song's time 0 (for FL, the start of the clip). */
  zero: number;
  steady: boolean;
}

export function timeline(transcript: Transcript): Timeline {
  const grid = transcript.grid;
  if (grid && grid.steady && grid.bpm > 0) {
    const spb = 60 / grid.bpm;
    const beatAtGrid = (s: number) => (s - grid.offset) / spb;
    const zero = beatAtGrid(0);
    const perBar = grid.perBar || 4;
    // The bar that holds time 0, unless only a sliver of it is in the song.
    let first = Math.floor(zero / perBar) * perBar;
    if (first + perBar - zero < 0.5) first += perBar;
    return { beatAt: beatAtGrid, secondsAt: (b) => grid.offset + b * spb, perBar, first, zero, steady: true };
  }
  const beats = fillBeats(transcript.beats);
  const { perBar, first } = meter({ ...transcript, beats });
  return { beatAt: (s) => beatAt(s, beats), secondsAt: (b) => secondsAt(b, beats), perBar, first, zero: beatAt(0, beats), steady: false };
}

export interface BarChord {
  /** Index into transcript.chords. */
  index: number;
  name: string;
  /** Where it starts in the bar, 0..perBar beats (0 when it carries over). */
  at: number;
  carried: boolean;
}

export interface Bar {
  number: number;
  /** First beat of the bar (beats from the song's first beat). */
  beat: number;
  start: number;
  end: number;
  chords: BarChord[];
}

/** "Am", "C/G", "F#m7"; "N.C." for no chord. */
export function chordName(span: Pick<ChordSpan, "root" | "quality" | "bass">, flats = false): string {
  if (span.root == null) return "N.C.";
  const quality = span.quality && span.quality in QUALITIES ? span.quality : "maj";
  const name = pcName(span.root, flats) + QUALITIES[quality][1];
  return span.bass != null && span.bass !== span.root ? `${name}/${pcName(span.bass, flats)}` : name;
}

/** Flat spelling when the song's chords lean to flat keys. */
export function prefersFlats(chords: ChordSpan[]): boolean {
  const flatRoots = new Set([1, 3, 5, 8, 10]); // Db Eb F Ab Bb
  const sharpRoots = new Set([2, 4, 6, 9, 11]); // D E F# A B
  let score = 0;
  for (const c of chords) {
    if (c.root == null) continue;
    const length = c.end - c.start;
    if (flatRoots.has(c.root)) score += length;
    if (sharpRoots.has(c.root)) score -= length;
  }
  return score > 0;
}

/** The chart as bars, each with the chords that sound in it. */
export function toBars(transcript: Transcript, flats = prefersFlats(transcript.chords)): Bar[] {
  const { chords, duration } = transcript;
  const time = timeline(transcript);
  const { perBar, first } = time;
  const total = time.beatAt(duration);
  const bars: Bar[] = [];
  for (let beat = first, number = 1; beat < total; beat += perBar, number++) {
    const start = Math.max(0, time.secondsAt(beat));
    const end = Math.min(duration, time.secondsAt(beat + perBar));
    if (end <= start) continue;
    const inBar: BarChord[] = [];
    chords.forEach((c, index) => {
      if (c.end <= start + 0.05 || c.start >= end - 0.05) return;
      const at = Math.max(0, Math.round((time.beatAt(c.start) - beat) * 2) / 2);
      if (at >= perBar) return;
      inBar.push({ index, name: chordName(c, flats), at, carried: c.start < start - 0.05 });
    });
    // A chord shorter than half a beat inside a bar only clutters the chart.
    const kept = inBar.filter((c, i) => {
      const span = chords[c.index];
      return inBar.length === 1 || c.carried || time.beatAt(span.end) - time.beatAt(span.start) >= 0.5 || i === 0;
    });
    bars.push({ number, beat, start, end, chords: kept });
  }
  return bars;
}

/** The chords between two bars, as FL's script takes them: in beats, each
 *  edge on the song's beat. From bar 1 they count from the song's start (the
 *  start of its audio clip in FL), else from the chosen bar. No chord leaves
 *  a gap. */
export function chordsForFl(transcript: Transcript, bars: Bar[], from: number, to: number): KnownChord[] {
  if (!bars.length) return [];
  const time = timeline(transcript);
  const a = bars[Math.max(0, Math.min(from, bars.length - 1))];
  const b = bars[Math.max(0, Math.min(to, bars.length - 1))];
  const origin = from <= 0 ? time.zero : a.beat;
  const lowest = from <= 0 ? -Infinity : a.beat;
  const finish = b === bars[bars.length - 1] ? time.beatAt(transcript.duration) : b.beat + time.perBar;
  const round = (x: number) => Math.round(x * 1e6) / 1e6;
  const out: KnownChord[] = [];
  for (const c of transcript.chords) {
    if (c.root == null || !c.quality) continue;
    const s = Math.max(lowest, Math.round(time.beatAt(c.start)));
    const e = Math.min(finish, Math.round(time.beatAt(c.end)));
    if (e - s < 1) continue;
    const start = round(Math.max(0, s - origin));
    const end = round(e - origin);
    const last = out[out.length - 1];
    if (last && last[2] === c.root && last[3] === c.quality && last[4] === (c.bass ?? null) && last[1] === start) {
      last[1] = end; // the same chord again: one longer chord
      continue;
    }
    out.push([start, end, c.root, c.quality, c.bass ?? null]);
  }
  return out;
}

/** The song's own notes for FL, on the same beats as chordsForFl: from the
 *  song's start (bar 1) or the chosen bar, cut at the last bar. */
export function notesForFl(transcript: Transcript, bars: Bar[], from: number, to: number, part: "keys" | "bass"): FlNote[] {
  const notes = transcript.played?.[part];
  if (!bars.length || !notes?.length) return [];
  const time = timeline(transcript);
  const a = bars[Math.max(0, Math.min(from, bars.length - 1))];
  const b = bars[Math.max(0, Math.min(to, bars.length - 1))];
  const origin = from <= 0 ? time.zero : a.beat;
  const lowest = from <= 0 ? -Infinity : a.beat;
  const finish = b === bars[bars.length - 1] ? time.beatAt(transcript.duration) : b.beat + time.perBar;
  const round = (x: number) => Math.round(x * 1e4) / 1e4;
  const out: FlNote[] = [];
  for (const n of notes) {
    const s = time.beatAt(n.start);
    const e = Math.min(finish, time.beatAt(n.end));
    if (s < lowest || s >= finish || e - s < 0.02) continue;
    out.push([round(Math.max(0, s - origin)), round(e - s), n.pitch, Math.round(n.velocity * 100) / 100]);
  }
  return out.sort((x, y) => x[0] - y[0] || x[2] - y[2]);
}

/** The FL tempo for the chart: the grid's, to a tenth of a BPM. */
export function flTempo(transcript: Transcript): number {
  return Math.round((transcript.grid?.bpm ?? transcript.bpm) * 10) / 10;
}

/** A Harte-style label for an edited chord, as the model writes them. */
export function labelFor(root: number | null, quality: string | null): string {
  if (root == null || !quality) return "N";
  const names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
  const harte: Record<string, string> = { m7: "min7", m9: "min9", m7b5: "hdim7", "7sus4": "sus4(b7)" };
  return `${names[root]}:${harte[quality] ?? quality}`;
}

/** Replace one chord of the chart (an edit in the app). */
export function withChord(chords: ChordSpan[], index: number, root: number | null, quality: string | null): ChordSpan[] {
  return chords.map((c, i) =>
    i === index ? { ...c, root, quality: root == null ? null : quality, bass: null, label: labelFor(root, quality), confidence: 1, heard: null } : c,
  );
}

/** A suggested chord (Guess) put in place, its bass kept. */
export function withGuess(chords: ChordSpan[], index: number, guess: Guess): ChordSpan[] {
  return chords.map((c, i) => (i === index ? { ...c, root: guess.root, quality: guess.quality, bass: guess.bass, label: guess.label, confidence: 1, heard: null } : c));
}

/** A chord the AI is not sure of: the model, free of the key, hears another
 *  chord for much of it. */
export function unsure(c: ChordSpan): boolean {
  return c.root != null && (c.heard != null || (c.confidence ?? 1) < 0.6);
}

export interface SongKey {
  tonic: number;
  mode: "major" | "minor";
  /** e.g. "A minor" */
  name: string;
  /** The scale's notes from the tonic, e.g. ["A", "B", "C", ...] */
  notes: string[];
  flats: boolean;
}

/**
 * The song's key from its chords: the major or minor scale that holds the
 * most chord time (each chord note counts), the tonic chord's time breaking
 * close calls, so a relative major/minor pair is told apart by which chord the
 * song lives on, then by its first and last chords.
 */
export function songKey(chords: ChordSpan[]): SongKey | null {
  const known = chords.filter((c) => c.root != null && c.quality && c.quality in QUALITIES && c.end > c.start);
  if (!known.length) return null;
  const weight = new Array(12).fill(0);
  for (const c of known) for (const pc of chordPcs(c.root!, c.quality!)) weight[pc] += c.end - c.start;
  const total = weight.reduce((a, b) => a + b, 0) || 1;
  const last = known[known.length - 1];
  let best: { tonic: number; mode: "major" | "minor"; score: number } | null = null;
  for (const mode of ["major", "minor"] as const) {
    for (let tonic = 0; tonic < 12; tonic++) {
      const scale = scalePcs(tonic, mode);
      let inScale = 0;
      for (let pc = 0; pc < 12; pc++) if (scale.has(pc)) inScale += weight[pc];
      const tonicQuality = mode === "major" ? ["maj", "maj7", "7", "9", "maj9", "sus2", "sus4"] : ["min", "m7", "m9"];
      const home = known.filter((c) => c.root === tonic && tonicQuality.includes(c.quality!)).reduce((a, c) => a + c.end - c.start, 0);
      const first = known[0];
      const ending =
        (last.root === tonic && tonicQuality.includes(last.quality!) ? 0.05 : 0) + (first.root === tonic && tonicQuality.includes(first.quality!) ? 0.05 : 0);
      const score = inScale / total + (0.5 * home) / (known.reduce((a, c) => a + c.end - c.start, 0) || 1) + ending;
      if (!best || score > best.score + 1e-9) best = { tonic, mode, score };
    }
  }
  return keyInfo(best!.tonic, best!.mode === "minor");
}

/** A key with its name and scale spelled. */
export function keyInfo(tonic: number, minor: boolean): SongKey {
  const mode = minor ? "minor" : "major";
  const flats = usesFlats(tonic, mode);
  const steps = minor ? [0, 2, 3, 5, 7, 8, 10] : [0, 2, 4, 5, 7, 9, 11];
  return { tonic, mode, flats, name: `${pcName(tonic, flats)} ${mode}`, notes: steps.map((s) => pcName(tonic + s, flats)) };
}

/** The chart's key: the one the chords were held to, else read from them. */
export function chartKey(transcript: Transcript): SongKey | null {
  return transcript.key ? keyInfo(transcript.key.tonic, transcript.key.minor) : songKey(transcript.chords);
}

/** The chords that belong to a key, as the chart editor offers them: the
 *  scale's triads and sevenths (a minor key adds the major V and V7). */
export function chordsInKey(key: SongKey): Guess[] {
  const steps = key.mode === "minor" ? [0, 2, 3, 5, 7, 8, 10] : [0, 2, 4, 5, 7, 9, 11];
  const scale = new Set(steps.map((s) => (key.tonic + s) % 12));
  const out: Guess[] = [];
  for (const quality of ["maj", "min", "dim", "7", "maj7", "m7", "m7b5", "sus2", "sus4"]) {
    for (const s of steps) {
      const root = (key.tonic + s) % 12;
      if (QUALITIES[quality][0].every((i) => scale.has((root + i) % 12))) out.push({ label: labelFor(root, quality), root, quality, bass: null });
    }
  }
  if (key.mode === "minor") {
    const five = (key.tonic + 7) % 12;
    out.push({ label: labelFor(five, "maj"), root: five, quality: "maj", bass: null }, { label: labelFor(five, "7"), root: five, quality: "7", bass: null });
  }
  return out;
}

/** The chord sounding at a time (seconds), or null. */
export function chordAt(chords: ChordSpan[], seconds: number): number | null {
  const i = chords.findIndex((c) => seconds >= c.start && seconds < c.end);
  return i >= 0 ? i : null;
}

const NUMERALS = ["I", "II", "III", "IV", "V", "VI", "VII"];

/** A chord's place in the key: its scale degree (1-7, null outside the
 *  scale or for no chord) and Roman numeral (lower case for minor and
 *  diminished chords, ° for diminished). */
export function degreeOf(chord: Pick<ChordSpan, "root" | "quality">, key: SongKey | null): { degree: number | null; numeral: string } {
  if (chord.root == null || !key) return { degree: null, numeral: "" };
  const steps = key.mode === "minor" ? [0, 2, 3, 5, 7, 8, 10] : [0, 2, 4, 5, 7, 9, 11];
  const index = steps.indexOf((chord.root - key.tonic + 12) % 12);
  if (index < 0) return { degree: null, numeral: "" };
  const q = chord.quality ?? "maj";
  const minor = ["min", "m7", "m9", "dim", "dim7", "m7b5", "mmaj7", "m6", "madd9"].includes(q);
  const dim = ["dim", "dim7", "m7b5"].includes(q);
  const base = minor ? NUMERALS[index].toLowerCase() : NUMERALS[index];
  const tail = q === "7" || q === "m7" || q === "maj7" ? (q === "maj7" ? "maj7" : "7") : "";
  return { degree: index + 1, numeral: `${base}${dim ? "°" : ""}${tail}` };
}
