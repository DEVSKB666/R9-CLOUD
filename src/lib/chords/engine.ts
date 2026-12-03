/** The bass-to-chords pipeline. Port of tools/fl-chords/r9chords/engine.py. */
import { Settings } from "./harmonize";
import { basicKey, harmonize } from "./harmonize";
import { resolve, type Key } from "./key";
import { RHYTHMS, render, spans, type ChordEvent, type Rhythm } from "./rhythm";
import { CHANGE_MODES, Timing, reduceBass, segment, type ChangeMode, type RawNote, type Segment } from "./segment";
import { STYLES } from "./styles";
import { SCALES, pcName, usesFlats, type Chord } from "./theory";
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
