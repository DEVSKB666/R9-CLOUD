/** The bass-to-chords pipeline. Port of tools/fl-chords/r9chords/engine.py. */
import { Settings } from "./harmonize";
import { basicKey, harmonize } from "./harmonize";
import { resolve, type Key } from "./key";
import { RHYTHMS, render, spans, type ChordEvent, type Rhythm } from "./rhythm";
import { CHANGE_MODES, Segment, Timing, reduceBass, segment, type ChangeMode, type RawNote } from "./segment";
import { STYLES } from "./styles";
import { Chord, QUALITIES, SCALES, pcName, usesFlats } from "./theory";
import { VOICING_MODES, lead, type Shape, type VoicingMode } from "./voicing";

export interface OptionInput {
  style?: string;
  spice?: number;
  mood?: number;
  extensions?: string;
  variation?: number;
  strictKey?: boolean;
  keyRoot?: number | null;
  keyMode?: string | null;
  change?: string;
  voicing?: string | null;
  rhythm?: string | null;
  voices?: number;
  register?: number;
  velocity?: number;
  humanize?: number;
}

export class Options {
  harmony: Settings;
  keyRoot: number | null;
  keyMode: string | null;
  change: ChangeMode;
  voicing: VoicingMode;
  rhythm: Rhythm;
  voices: number;
  register: number;
  velocity: number;
  humanize: number;
  constructor(kw: OptionInput = {}) {
    this.harmony = new Settings(kw.style ?? "EDM / Future Bass", kw.spice ?? 0.25, kw.mood ?? 0.0, kw.extensions ?? "auto", kw.variation ?? 0, kw.strictKey ?? false);
    this.keyRoot = kw.keyRoot ?? null;
    this.keyMode = kw.keyMode && kw.keyMode in SCALES ? kw.keyMode : null;
    const change = kw.change ?? "auto";
    this.change = (CHANGE_MODES as readonly string[]).includes(change) ? (change as ChangeMode) : "auto";
    const style = STYLES[this.harmony.style];
    this.voicing = (VOICING_MODES as readonly string[]).includes(kw.voicing ?? "") ? (kw.voicing as VoicingMode) : (style.voicing as VoicingMode);
    this.rhythm = (RHYTHMS as readonly string[]).includes(kw.rhythm ?? "") ? (kw.rhythm as Rhythm) : (style.rhythm as Rhythm);
    this.voices = Math.max(3, Math.min(6, Math.trunc(kw.voices ?? 4)));
    if (style.basic) this.voices = 3; // Basic: plain three-note chords
    this.register = Math.max(48, Math.min(84, Math.trunc(kw.register ?? 67)));
    this.velocity = Math.max(0.05, Math.min(1.0, kw.velocity ?? 0.78));
    this.humanize = Math.max(0.0, Math.min(1.0, kw.humanize ?? 0.2));
  }
}

export interface Result {
  key: Key | null;
  segments: Segment[];
  chords: Chord[];
  voicings: Shape[];
  events: ChordEvent[];
  /** [time, chord symbol] at each chord change */
  names: [number, string][];
  /** chord symbol of every segment */
  symbols: string[];
  bass: RawNote[];
  ppq: number;
  timing: Timing;
}

export function keyName(key: Key | null): string {
  return key ? `${pcName(key.tonic, usesFlats(key.tonic, key.mode))} ${key.mode}` : "";
}

export function run(
  raw: RawNote[],
  ppq = 96,
  tsnum = 4,
  tsden = 4,
  options: Options = new Options(),
  flRoot: number | null = null,
  flHelper: string | null = null,
): Result {
  const timing = new Timing(ppq, tsnum, tsden);
  const bass = reduceBass(raw);
  const empty: Result = { key: null, segments: [], chords: [], voicings: [], events: [], names: [], symbols: [], bass: [], ppq: timing.ppq, timing };
  if (!bass.length) return empty;
  let key = resolve(bass, timing.beat, timing.metric, options.keyRoot, options.keyMode, flRoot, flHelper);
  const segments = segment(bass, timing, options.change);
  if (STYLES[options.harmony.style].basic) key = basicKey(segments, key);
  const chords = harmonize(segments, key, options.harmony);
  const voicings = lead(chords, segments, options.voices, options.voicing, options.register);
  const events = render(segments, chords, voicings, timing, options.rhythm, options.velocity, options.humanize, options.harmony.variation);
  const flats = usesFlats(key.tonic, key.mode);
  const symbols = chords.map((chord, i) => chord.name(segments[i].anchor, flats));
  const names: [number, string][] = [];
  spans(segments).forEach(([start], i) => {
    if (!names.length || names[names.length - 1][1] !== symbols[i]) names.push([start, symbols[i]]);
  });
  return {
    key,
    segments,
    chords,
    voicings,
    events,
    names,
    symbols,
    bass: bass.map((n) => [n.pitch, n.onset, n.length] as RawNote),
    ppq: timing.ppq,
    timing,
  };
}

/** A chord already known (from a song): ticks, pitch classes, bass null = the root, root null = no chord. */
export type KnownChord = [start: number, end: number, root: number | null, quality: string | null, bass: number | null];

const BASS_LOW = 28; // E1: the bass of a chord sits in E1..D#2
const mod12 = (n: number) => ((n % 12) + 12) % 12;

/** Port of run_from_chords: voice and play known chords like run() does. */
export function runFromChords(chords: KnownChord[], ppq = 96, tsnum = 4, tsden = 4, options: Options = new Options()): Result {
  const timing = new Timing(ppq, tsnum, tsden);
  const segments: Segment[] = [];
  const picked: Chord[] = [];
  for (const [start, end, root, quality, bass] of [...chords].sort((a, b) => a[0] - b[0])) {
    if (root === null || end <= start || !quality || !(quality in QUALITIES)) continue;
    const seg = new Segment(Math.trunc(start), Math.trunc(end));
    seg.anchor = mod12(bass ?? root);
    seg.anchorPitch = BASS_LOW + mod12(seg.anchor - BASS_LOW);
    seg.maxPitch = seg.anchorPitch;
    seg.hits = [[seg.start, seg.end - seg.start]];
    segments.push(seg);
    picked.push(new Chord(root, quality));
  }
  const empty: Result = { key: null, segments: [], chords: [], voicings: [], events: [], names: [], symbols: [], bass: [], ppq: timing.ppq, timing };
  if (!segments.length) return empty;
  segments.forEach((seg, i) => {
    if (i + 1 < segments.length) seg.end = Math.min(seg.end, segments[i + 1].start);
  });
  const voicings = lead(picked, segments, options.voices, options.voicing, options.register);
  const events = segments.flatMap((seg, i) =>
    render([seg], [picked[i]], [voicings[i]], timing, options.rhythm, options.velocity, options.humanize, options.harmony.variation + i),
  );
  const symbols = picked.map((chord, i) => chord.name(segments[i].anchor));
  const names: [number, string][] = [];
  segments.forEach((seg, i) => {
    if (!names.length || names[names.length - 1][1] !== symbols[i]) names.push([seg.start, symbols[i]]);
  });
  return { key: null, segments, chords: picked, voicings, events, names, symbols, bass: bassFromChords(chords).map(([p, t, l]) => [p, t, l] as RawNote), ppq: timing.ppq, timing };
}

/** Port of bass_from_chords: one low note per chord, [pitch, start, length, velocity]. */
export function bassFromChords(chords: KnownChord[], velocity = 0.85): [number, number, number, number][] {
  const out: [number, number, number, number][] = [];
  for (const [start, end, root, , bass] of [...chords].sort((a, b) => a[0] - b[0])) {
    if (root === null || end <= start) continue;
    const pc = mod12(bass ?? root);
    out.push([BASS_LOW + mod12(pc - BASS_LOW), Math.trunc(start), Math.trunc(end - start), velocity]);
  }
  for (let i = 0; i + 1 < out.length; i++) out[i][2] = Math.max(1, Math.min(out[i][2], out[i + 1][1] - out[i][1]));
  return out;
}
