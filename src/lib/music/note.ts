/** A note's pitch: name, MIDI number and frequency, equal temperament at A4 = 440 Hz. */
import { mod, pcName } from "../chords/theory";
import { notePc } from "./theory";

export interface NoteInfo {
  /** Scientific name: middle C is C4. */
  note: string;
  midi: number;
  hz: number;
  /** FL Studio's piano roll calls middle C "C5". */
  flName: string;
  /** Length of one cycle, for kick and 808 design. */
  periodMs: number;
  /** How far the asked frequency is from the note, in cents. */
  askedHz?: number;
  cents?: number;
  /** The same note in the octaves a producer uses. */
  octaves: { note: string; hz: number }[];
}

const round = (n: number, places: number) => Math.round(n * 10 ** places) / 10 ** places;
export const midiToHz = (midi: number) => 440 * 2 ** ((midi - 69) / 12);

function describe(midi: number, flats: boolean): NoteInfo {
  const pc = mod(midi, 12);
  const name = pcName(pc, flats);
  const octave = Math.floor(midi / 12) - 1;
  return {
    note: `${name}${octave}`,
    midi,
    hz: round(midiToHz(midi), 2),
    flName: `${name}${octave + 1}`,
    periodMs: round(1000 / midiToHz(midi), 2),
    octaves: [0, 1, 2, 3, 4, 5, 6].map((o) => ({ note: `${name}${o}`, hz: round(midiToHz((o + 1) * 12 + pc), 2) })),
  };
}

/** "A4", "C#2", "Bb1"; without an octave the one 808s sit in (1). Null when it is not a note. */
export function noteByName(text: string): NoteInfo | null {
  const m = text.trim().match(/^([A-Ga-g][#♯b♭]?)\s*(-1|[0-9])?$/);
  const pc = m ? notePc(m[1]!) : null;
  if (!m || pc === null) return null;
  // "Cb4" is the B below C4, and "B#3" the C above B3.
  const letter = notePc(m[1]![0]!)!;
  const shift = /[#♯]/.test(m[1]!) ? 1 : /[b♭]/.test(m[1]!.slice(1)) ? -1 : 0;
  const midi = (Number(m[2] ?? 1) + 1) * 12 + letter + shift;
  return midi < 0 || midi > 127 ? null : describe(midi, shift < 0);
}

/** The note nearest a frequency, and how many cents off it is. */
export function noteByHz(hz: number): NoteInfo | null {
  if (!(hz >= 8 && hz <= 20_000)) return null;
  const exact = 69 + 12 * Math.log2(hz / 440);
  const midi = Math.round(exact);
  return { ...describe(midi, false), askedHz: hz, cents: Math.round((exact - midi) * 100) };
}
