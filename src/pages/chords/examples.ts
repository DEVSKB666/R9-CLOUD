import type { RawNote } from "../../lib/chords/segment";

/** Example basslines for the preview. In FL Studio the chords follow your own bass. */
export interface ExampleBass {
  id: string;
  name: string;
  bpm: number;
  notes: RawNote[];
}

export const PPQ = 96;
/** FL Studio numbering: 60 = C5, so these basses sit around C3 = 36. */
const [C, , D, , E, F, , G, , A, , B] = Array.from({ length: 12 }, (_, i) => 36 + i);
const beats = (...notes: [number, number, number][]): RawNote[] =>
  notes.map(([p, s, l]) => [p, Math.round(s * PPQ), Math.round(l * PPQ)]);
const bars = (...pitches: number[]) => beats(...pitches.map((p, i) => [p, i * 4, 4] as [number, number, number]));
/** A bass note on every beat, as in 3 cha dance music. */
const fourOnTheFloor = (...pitches: number[]) =>
  beats(...pitches.flatMap((p, bar) => [0, 1, 2, 3].map((b) => [p, bar * 4 + b, 0.5] as [number, number, number])));

export const EXAMPLES: ExampleBass[] = [
  { id: "samcha", name: "Sam Cha", bpm: 136, notes: fourOnTheFloor(A - 12, F - 12, C, G - 12) },
  { id: "edm", name: "EDM", bpm: 128, notes: bars(A - 12, F - 12, C, G - 12) },
  { id: "pop", name: "Pop", bpm: 100, notes: bars(C, G - 12, A - 12, F - 12) },
  {
    id: "trap",
    name: "Trap 808",
    bpm: 140,
    notes: beats(
      [A - 12, 0, 0.75], [A - 12, 1.5, 0.5], [A - 12, 2.5, 1.5],
      [F - 12, 4, 0.75], [F - 12, 5.5, 0.5], [F - 12, 6.5, 1.5],
      [C, 8, 0.75], [C, 9.5, 0.5], [C, 10.5, 1.5],
      [G - 12, 12, 0.75], [G - 12, 13.5, 0.5], [E - 12, 14.5, 1.5],
    ),
  },
  {
    id: "walking",
    name: "Walking bass",
    bpm: 110,
    notes: beats(...[C, E, G, A, F - 12, A - 12, C, A - 12, D, F, A - 12, C, G - 12, B - 12, D, F].map((p, i) => [p, i, 1] as [number, number, number])),
  },
];
