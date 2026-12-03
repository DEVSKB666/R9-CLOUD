/**
 * A song's chord chart (from R9's chord AI) laid on its beats: bars, chord
 * names, and the chords in beats for FL Studio.
 */
import type { KnownChord } from "../../../lib/chords/engine";
import { pcName, QUALITIES } from "../../../lib/chords/theory";

/** One chord span as the Rust side saves it (seconds). */
export interface ChordSpan {
  start: number;
  end: number;
  label: string;
  root: number | null;
  quality: string | null;
  bass: number | null;
}

export interface Transcript {
  duration: number;
  bpm: number;
  beats: number[];
  downbeats: number[];
  chords: ChordSpan[];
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
export function toBars(transcript: Transcript): Bar[] {
  const { beats, chords, duration } = transcript;
  const { perBar, first } = meter(transcript);
  const flats = prefersFlats(chords);
  const total = beatAt(duration, beats);
  const bars: Bar[] = [];
  for (let beat = first, number = 1; beat < total; beat += perBar, number++) {
    const start = Math.max(0, secondsAt(beat, beats));
    const end = Math.min(duration, secondsAt(beat + perBar, beats));
    if (end <= start) continue;
    const inBar: BarChord[] = [];
    chords.forEach((c, index) => {
      if (c.end <= start + 0.05 || c.start >= end - 0.05) return;
      const at = Math.max(0, Math.round((beatAt(c.start, beats) - beat) * 2) / 2);
      if (at >= perBar) return;
      inBar.push({ index, name: chordName(c, flats), at, carried: c.start < start - 0.05 });
    });
    // A chord shorter than half a beat inside a bar only clutters the chart.
    const kept = inBar.filter((c, i) => {
      const span = chords[c.index];
      return inBar.length === 1 || c.carried || beatAt(span.end, beats) - beatAt(span.start, beats) >= 0.5 || i === 0;
    });
    bars.push({ number, beat, start, end, chords: kept });
  }
  return bars;
}

/** The chords between two bars, in beats from the first bar's start and
 *  snapped to the beat, as FL's script takes them. No chord leaves a gap. */
export function chordsForFl(transcript: Transcript, bars: Bar[], from: number, to: number): KnownChord[] {
  if (!bars.length) return [];
  const a = bars[Math.max(0, Math.min(from, bars.length - 1))];
  const b = bars[Math.max(0, Math.min(to, bars.length - 1))];
  const begin = a.beat;
  const finish = b.beat + (b === bars[bars.length - 1] ? beatAt(transcript.duration, transcript.beats) - b.beat : beatsIn(bars, to));
  const out: KnownChord[] = [];
  for (const c of transcript.chords) {
    if (c.root == null || !c.quality) continue;
    const s = Math.max(begin, Math.round(beatAt(c.start, transcript.beats)));
    const e = Math.min(finish, Math.round(beatAt(c.end, transcript.beats)));
    if (e - s < 1) continue;
    const last = out[out.length - 1];
    if (last && last[2] === c.root && last[3] === c.quality && last[4] === (c.bass ?? null) && last[1] === s - begin) {
      last[1] = e - begin; // the same chord again: one longer chord
      continue;
    }
    out.push([s - begin, e - begin, c.root, c.quality, c.bass ?? null]);
  }
  return out;
}

function beatsIn(bars: Bar[], index: number): number {
  const next = bars[index + 1];
  return next ? next.beat - bars[index].beat : 4;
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
  return chords.map((c, i) => (i === index ? { ...c, root, quality: root == null ? null : quality, bass: null, label: labelFor(root, quality) } : c));
}
