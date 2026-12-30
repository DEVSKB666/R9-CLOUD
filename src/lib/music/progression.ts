/**
 * Chord progressions in a style, built by the app's own chord engine. A
 * four-bar bass line on the style's own loop is run through the same
 * harmoniser the Chords page and the FL Studio script use, so the result is
 * the engine's answer for that key and style, the same every time it is asked.
 */
import { keyName, Options, run, type KnownChord, type Result } from "../chords/engine";
import type { RawNote } from "../chords/segment";
import { STYLE_NAMES, STYLES, type StyleName } from "../chords/styles";
import { SCALES, mod } from "../chords/theory";
import type { MusicKey } from "./theory";

export const PPQ = 96;
const BAR = PPQ * 4;
/** Bass register the examples use: C3 = 36 in FL Studio numbering. */
const LOW = 36;

/** Words a producer uses for each style, matched case-insensitively. */
const STYLE_WORDS: [RegExp, StyleName][] = [
  [/lo-?fi|jazz|chill ?hop/i, "Lo-fi / Jazz"],
  [/r&b|rnb|neo.?soul|soul/i, "R&B / Neo-Soul"],
  [/trap|hip.?hop|drill|rap|808/i, "Trap / Hip-hop"],
  [/house|deep|tech.?house|garage/i, "House / Deep"],
  [/edm|future|bass music|dubstep|melodic|big room|trance|progressive/i, "EDM / Future Bass"],
  [/basic|sam ?cha|3 ?cha|simple|ง่าย|สามช่า/i, "Basic"],
  [/pop|ballad|ป๊อป/i, "Pop"],
];

export function styleFor(text: string | null | undefined): StyleName {
  const word = (text ?? "").trim();
  const exact = STYLE_NAMES.find((s) => s.toLowerCase() === word.toLowerCase());
  return exact ?? STYLE_WORDS.find(([re]) => re.test(word))?.[1] ?? "Pop";
}

export interface Progression {
  style: StyleName;
  key: string;
  /** One chord per bar, as the engine names them. */
  symbols: string[];
  /** The chords for FL Studio's script: [start, end] in beats. */
  forFl: KnownChord[];
  /** The engine's full answer, for drawing and playing the chords. */
  result: Result;
  bpm: number;
}

/** Which of the style's loops to use; `variation` steps through them. */
function loopOf(style: StyleName, minor: boolean, variation: number): number[] {
  const loops = minor ? STYLES[style].minor : STYLES[style].major;
  return loops[mod(variation, loops.length)]!;
}

/** Bass notes on the scale's steps the loop names, one bar each. */
function bassLine(key: MusicKey, loop: number[]): RawNote[] {
  const scale = SCALES[key.mode]!;
  return loop.map((offset, bar) => {
    // A loop offset is semitones from the tonic; keep it in the scale.
    const step = scale.includes(offset) ? offset : scale.reduce((best, s) => (Math.abs(s - offset) < Math.abs(best - offset) ? s : best), 0);
    return [LOW + mod(key.tonic + step, 12), bar * BAR, BAR] as RawNote;
  });
}

const minorLike = (mode: string) => ["minor", "dorian", "phrygian", "harmonic minor"].includes(mode);

/** A four-bar progression in `key`, in `style`. The same input always gives the same chords. */
export function makeProgression(key: MusicKey, style: StyleName, variation = 0, bpm = 120): Progression {
  const loop = loopOf(style, minorLike(key.mode), variation);
  const options = new Options({ style, keyRoot: key.tonic, keyMode: key.mode, change: "bar", variation: 0, strictKey: style === "Basic" });
  const result = run(bassLine(key, loop), PPQ, 4, 4, options);
  const symbols = result.symbols.slice(0, loop.length);
  const forFl: KnownChord[] = result.chords.slice(0, loop.length).map((chord, bar) => [bar * 4, bar * 4 + 4, chord.root, chord.quality, result.segments[bar]?.anchor ?? null]);
  return { style, key: keyName(result.key), symbols, forFl, result, bpm };
}
