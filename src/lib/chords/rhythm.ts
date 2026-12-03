/** How chords are played. Port of tools/fl-chords/r9chords/rhythm.py. */
import type { Chord } from "./theory";
import type { Segment, Timing } from "./segment";
import type { Shape } from "./voicing";

export const RHYTHMS = ["Sustain", "Follow bass", "Stabs", "Offbeat", "Pulse 1/8", "Arp", "Sam Cha"] as const;
export type Rhythm = (typeof RHYTHMS)[number];

/** Python's round(): halves go to the even neighbour. */
export function pyRound(x: number): number {
  const floor = Math.floor(x);
  const diff = x - floor;
  if (diff > 0.5) return floor + 1;
  if (diff < 0.5) return floor;
  return floor % 2 === 0 ? floor : floor + 1;
}

const M = 2147483647n;
class Rng {
  private state: number;
  constructor(seed: number) {
    const s = Number((BigInt(Math.trunc(seed)) * 2654435761n + 12345n) % M);
    this.state = s || 1;
  }
  uniform() {
    this.state = (this.state * 48271) % 2147483647;
    return (this.state / 2147483647.0) * 2.0 - 1.0;
  }
}

export interface ChordEvent {
  pitch: number;
  time: number;
  length: number;
  velocity: number;
  hit: number;
}
const event = (pitch: number, time: number, length: number, velocity: number, hit: number): ChordEvent => ({
  pitch,
  time: Math.trunc(time),
  length: Math.max(1, Math.trunc(length)),
  velocity,
  hit,
});

export function spans(segments: Segment[]): [number, number][] {
  return segments.map((seg, i) => {
    const start = seg.chordStart;
    const end = i + 1 < segments.length ? segments[i + 1].chordStart : seg.end;
    return [start, Math.max(end, start + 1)];
  });
}

function grid(start: number, end: number, step: number, offset = 0.0): number[] {
  let t = Math.trunc(Math.floor(start / step)) * step + offset;
  while (t < start - 1e-6) t += step;
  const times: number[] = [];
  while (t < end - 1e-6) {
    times.push(Math.trunc(pyRound(t)));
    t += step;
  }
  return times;
}

function hitsFor(seg: Segment, span: [number, number], rhythm: Rhythm, timing: Timing): [number, number][] {
  const [start, end] = span;
  const beat = timing.beat;
  if (rhythm === "Follow bass") {
    let attacks = seg.hits.filter(([t]) => start <= t && t < end);
    if (!attacks.length) attacks = [[start, end - start]];
    return attacks.map(([t, l], i) => {
      const nxt = i + 1 < attacks.length ? attacks[i + 1][0] : end;
      return [t, Math.max(Math.min(l, nxt - t, end - t), timing.ppq / 8.0)] as [number, number];
    });
  }
  if (rhythm === "Stabs") return grid(start, end, beat).map((t) => [t, beat * 0.5]);
  // Thai dance (3 cha): a short 1/16 stab on every "and".
  if (rhythm === "Sam Cha") return grid(start, end, beat, beat / 2.0).map((t) => [t, beat * 0.25]);
  if (rhythm === "Offbeat") return grid(start, end, beat, beat / 2.0).map((t) => [t, beat * 0.4]);
  if (rhythm === "Pulse 1/8") return grid(start, end, beat / 2.0).map((t) => [t, (beat / 2.0) * 0.85]);
  return [[start, end - start]];
}

const sameShape = (a: Shape, b: Shape) => a.length === b.length && a.every((v, i) => v === b[i]);
const clamp = (v: number) => Math.max(0.05, Math.min(1.0, v));

export function render(
  segments: Segment[],
  chords: Chord[],
  voicings: Shape[],
  timing: Timing,
  rhythm: Rhythm = "Sustain",
  velocity = 0.78,
  humanize = 0.2,
  seed = 0,
): ChordEvent[] {
  const rng = new Rng(seed + 7919 * segments.length);
  const events: ChordEvent[] = [];
  let hit = 0;
  const chordSpans = spans(segments);
  let merged: [number, [number, number]][];
  if (rhythm === "Sustain") {
    merged = [];
    chordSpans.forEach((span, i) => {
      const lastEntry = merged[merged.length - 1];
      if (lastEntry && chords[i].key === chords[lastEntry[0]].key && sameShape(voicings[i], voicings[lastEntry[0]])) {
        merged[merged.length - 1] = [lastEntry[0], [lastEntry[1][0], span[1]]];
      } else merged.push([i, span]);
    });
  } else merged = chordSpans.map((span, i) => [i, span]);
  const strum = rhythm === "Sustain" || rhythm === "Follow bass" ? (timing.ppq / 48.0) * humanize : 0.0;
  for (const [i, span] of merged) {
    const voicing = voicings[i];
    if (rhythm === "Arp") {
      const step = timing.beat / 4.0;
      grid(span[0], span[1], step).forEach((t, n) => {
        const pitch = voicing[n % voicing.length];
        const vel = velocity + (timing.metric(t) >= 0.6 ? 0.05 : 0.0) + rng.uniform() * 0.12 * humanize;
        events.push(event(pitch, t, step * 0.95, clamp(vel), hit));
        hit += 1;
      });
      continue;
    }
    for (const [t, length] of hitsFor(segments[i], span, rhythm, timing)) {
      const accent = timing.metric(t) >= 0.75 ? 0.05 : 0.0;
      voicing.forEach((pitch, v) => {
        const offset = Math.trunc(pyRound(v * strum));
        const vel = velocity + accent + rng.uniform() * 0.12 * humanize;
        events.push(event(pitch, t + offset, Math.max(1, length - offset), clamp(vel), hit));
      });
      hit += 1;
    }
  }
  return events;
}
