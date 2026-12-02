/** From bass notes to harmonic segments. Port of tools/fl-chords/r9chords/segment.py. */
import { mod } from "./theory";

export const CHANGE_MODES = ["auto", "note", "beat", "2beats", "bar", "2bars"] as const;
export type ChangeMode = (typeof CHANGE_MODES)[number];

export class Timing {
  readonly ppq: number;
  readonly tsnum: number;
  readonly tsden: number;
  readonly beat: number;
  readonly bar: number;
  constructor(ppq = 96, tsnum = 4, tsden = 4) {
    this.ppq = ppq && ppq > 0 ? Math.trunc(ppq) : 96;
    this.tsnum = tsnum && tsnum > 0 ? Math.trunc(tsnum) : 4;
    this.tsden = tsden && tsden > 0 ? Math.trunc(tsden) : 4;
    this.beat = (this.ppq * 4.0) / this.tsden;
    this.bar = this.beat * this.tsnum;
  }

  metric = (tick: number): number => {
    const pos = mod(tick, this.bar);
    const beat = this.beat;
    const on = (step: number) => Math.abs(pos / step - Math.round(pos / step)) < 1e-6;
    if (pos < 1e-6 || Math.abs(pos - this.bar) < 1e-6) return 1.0;
    if (this.tsnum % 2 === 0 && on(this.bar / 2.0)) return 0.75;
    if (on(beat)) return 0.6;
    if (on(beat / 2.0)) return 0.35;
    if (on(beat / 4.0)) return 0.2;
    return 0.1;
  };
}

export class BassNote {
  eff: number;
  constructor(
    public pitch: number,
    public onset: number,
    public length: number,
  ) {
    this.pitch = Math.trunc(pitch);
    this.onset = Math.trunc(onset);
    this.length = Math.trunc(length);
    this.eff = this.onset;
  }
  get end() {
    return this.onset + this.length;
  }
}

export type RawNote = [pitch: number, time: number, length: number];

export function reduceBass(raw: RawNote[]): BassNote[] {
  const notes = raw
    .filter(([, , l]) => l > 0)
    .map(([p, t, l]) => [Math.trunc(p), Math.trunc(t), Math.trunc(l)] as RawNote)
    .sort((a, b) => a[1] - b[1] || a[0] - b[0]);
  const out: BassNote[] = [];
  for (const [pitch, time, length] of notes) {
    const current = out[out.length - 1];
    if (current) {
      if (time === current.onset) continue;
      if (time < current.end) {
        if (pitch > current.pitch) continue;
        current.length = time - current.onset;
      }
    }
    out.push(new BassNote(pitch, time, length));
  }
  return out.filter((n) => n.length > 0);
}

export class Segment {
  weights = new Map<number, number>();
  total = 0;
  anchor = 0;
  anchorPitch = 36;
  maxPitch = 36;
  pedal = false;
  hits: [number, number][] = [];
  chordStart: number;
  constructor(
    public start: number,
    public end: number,
  ) {
    this.chordStart = start;
  }
}

/** Python's max(d, key=lambda k: (d[k], -k)): first key with the largest value, lower pc on ties. */
function argmaxPc(weights: Map<number, number>): number {
  let best: number | null = null;
  for (const [pc, w] of weights) {
    if (best === null) best = pc;
    else {
      const bw = weights.get(best)!;
      if (w > bw || (w === bw && -pc > -best)) best = pc;
    }
  }
  return best ?? 0;
}

function dominantShare(notes: BassNote[], start: number, end: number): [number | null, number] {
  const weight = new Map<number, number>();
  for (const n of notes) {
    const overlap = Math.min(n.end, end) - Math.max(n.onset, start);
    if (overlap > 0) weight.set(mod(n.pitch, 12), (weight.get(mod(n.pitch, 12)) ?? 0) + overlap);
  }
  let total = 0;
  for (const v of weight.values()) total += v;
  if (!total) return [null, 0];
  const pc = argmaxPc(weight);
  return [pc, weight.get(pc)! / total];
}

export function autoLength(notes: BassNote[], timing: Timing): number {
  if (timing.tsnum % 2 || !notes.length) return timing.bar;
  const half = timing.bar / 2.0;
  const firstBar = Math.trunc(Math.floor(notes[0].onset / timing.bar));
  const lastBar = Math.trunc(Math.floor((notes[notes.length - 1].end - 1) / timing.bar));
  let bars = 0;
  let changes = 0;
  for (let b = firstBar; b <= lastBar; b++) {
    const start = b * timing.bar;
    const [a, shareA] = dominantShare(notes, start, start + half);
    const [c, shareC] = dominantShare(notes, start + half, start + timing.bar);
    if (a === null && c === null) continue;
    bars += 1;
    if (a !== null && c !== null && a !== c && shareA >= 0.6 && shareC >= 0.6) changes += 1;
  }
  return bars && changes / bars >= 0.5 ? half : timing.bar;
}

function gridLength(mode: ChangeMode, notes: BassNote[], timing: Timing) {
  if (mode === "beat") return timing.beat;
  if (mode === "2beats") return timing.beat * 2;
  if (mode === "bar") return timing.bar;
  if (mode === "2bars") return timing.bar * 2;
  return autoLength(notes, timing);
}

function markAnticipations(notes: BassNote[], length: number, timing: Timing) {
  for (const n of notes) {
    n.eff = n.onset;
    const boundary = -Math.floor(-n.onset / length) * length;
    const lead = boundary - n.onset;
    if (lead > 0 && lead <= timing.beat / 2.0 && n.end > boundary + timing.beat / 4.0) n.eff = Math.trunc(boundary);
  }
}

function fill(seg: Segment, notes: BassNote[], timing: Timing): boolean {
  const weights = new Map<number, number>();
  const anchorNotes = new Map<number, BassNote[]>();
  for (const n of notes) {
    const overlap = Math.min(n.end, seg.end) - Math.max(n.eff, seg.start);
    if (overlap <= 0) continue;
    const held = n.eff < seg.start;
    const strength = held ? 0.5 : timing.metric(n.eff);
    let w = (overlap / timing.beat) * (0.5 + strength);
    if (n.eff <= seg.start && seg.start < n.end) w *= 1.5;
    const pc = mod(n.pitch, 12);
    weights.set(pc, (weights.get(pc) ?? 0.0) + w);
    if (!anchorNotes.has(pc)) anchorNotes.set(pc, []);
    anchorNotes.get(pc)!.push(n);
    if (seg.start <= n.eff && n.eff < seg.end) seg.hits.push([n.onset, n.length]);
  }
  if (!weights.size) return false;
  seg.weights = weights;
  let total = 0;
  for (const v of weights.values()) total += v;
  seg.total = total;
  seg.anchor = argmaxPc(weights);
  const owners = anchorNotes.get(seg.anchor)!;
  seg.anchorPitch = Math.min(...owners.map((n) => n.pitch));
  seg.maxPitch = Math.max(...[...anchorNotes.values()].flat().map((n) => n.pitch));
  seg.pedal = owners.every((n) => n.eff < seg.start);
  seg.hits.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  seg.chordStart = Math.min(seg.start, ...seg.hits.map(([t]) => t));
  return true;
}

export function segment(notes: BassNote[], timing: Timing, mode: ChangeMode = "auto"): Segment[] {
  if (!notes.length) return [];
  let slots: [number, number][] = [];
  if (mode === "note") {
    for (const n of notes) n.eff = n.onset;
    notes.forEach((n, i) => {
      const end = i + 1 < notes.length ? notes[i + 1].onset : n.end;
      slots.push([n.onset, Math.max(end, n.onset + 1)]);
    });
  } else {
    const length = gridLength(mode, notes, timing);
    markAnticipations(notes, length, timing);
    const first = Math.min(...notes.map((n) => n.eff));
    const last = Math.max(...notes.map((n) => n.end));
    let start = Math.floor(first / length) * length;
    slots = [];
    while (start < last) {
      slots.push([Math.trunc(start), Math.trunc(Math.min(start + length, last))]);
      start += length;
    }
  }
  const out: Segment[] = [];
  for (const [start, end] of slots) {
    const seg = new Segment(start, end);
    if (fill(seg, notes, timing)) out.push(seg);
    else if (out.length) out[out.length - 1].end = end;
  }
  return out;
}
