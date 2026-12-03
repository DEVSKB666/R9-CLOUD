import { describe, expect, it } from "vitest";
import fixtures from "./fixtures.json";
import songFixtures from "./fixtures-song.json";
import { Options, bassFromChords, run, runFromChords, type KnownChord, type OptionInput } from "./engine";
import { readMidi, writeMidi } from "./midi";
import type { RawNote } from "./segment";

type PyOptions = Record<string, string | number | null>;
interface Fixture {
  name: string;
  input: { notes: RawNote[]; ppq: number; tsnum: number; tsden: number; options: PyOptions; flRoot: number | null; flHelper: string | null };
  expected: {
    key: [number, string] | null;
    symbols: string[];
    names: [number, string][];
    voicings: number[][];
    events: [number, number, number, number][];
  };
}

const CAMEL: Record<string, keyof OptionInput> = { key_root: "keyRoot", key_mode: "keyMode", strict_key: "strictKey" };
function toOptions(py: PyOptions): Options {
  const input: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(py)) input[CAMEL[k] ?? k] = v;
  return new Options(input as OptionInput);
}

describe("TypeScript engine matches the FL Studio script (Python) exactly", () => {
  for (const f of fixtures as unknown as Fixture[]) {
    it(f.name, () => {
      const { notes, ppq, tsnum, tsden, options, flRoot, flHelper } = f.input;
      const result = run(notes, ppq, tsnum, tsden, toOptions(options), flRoot, flHelper);
      expect(result.key ? [result.key.tonic, result.key.mode] : null).toEqual(f.expected.key);
      expect(result.symbols).toEqual(f.expected.symbols);
      expect(result.names).toEqual(f.expected.names);
      expect(result.voicings).toEqual(f.expected.voicings);
      expect(result.events.length).toBe(f.expected.events.length);
      result.events.forEach((e, i) => {
        const [pitch, time, length, velocity] = f.expected.events[i];
        expect([e.pitch, e.time, e.length]).toEqual([pitch, time, length]);
        expect(e.velocity).toBeCloseTo(velocity, 9);
      });
    });
  }
});

describe("Chords from a song match the FL Studio script (Python) exactly", () => {
  type SongFixture = { name: string; input: { chords: KnownChord[]; options: PyOptions }; expected: { names: [number, string][]; voicings: number[][]; events: number[][]; bass: number[][] } };
  for (const f of songFixtures as unknown as SongFixture[]) {
    it(f.name, () => {
      const result = runFromChords(f.input.chords, 96, 4, 4, toOptions(f.input.options));
      expect(result.names).toEqual(f.expected.names);
      expect(result.voicings).toEqual(f.expected.voicings);
      expect(result.events.length).toBe(f.expected.events.length);
      result.events.forEach((e, i) => {
        const [pitch, time, length, velocity] = f.expected.events[i];
        expect([e.pitch, e.time, e.length]).toEqual([pitch, time, length]);
        expect(e.velocity).toBeCloseTo(velocity, 9);
      });
      expect(bassFromChords(f.input.chords)).toEqual(f.expected.bass);
    });
  }
});

interface SongFixture {
  name: string;
  input: { chords: KnownChord[]; ppq: number; options: PyOptions };
  expected: { names: [number, string][]; voicings: number[][]; events: [number, number, number, number][]; bass: [number, number, number, number][] };
}

describe("chords from a song match the FL Studio script (Python)", () => {
  for (const f of songFixtures as unknown as SongFixture[]) {
    it(f.name, () => {
      const result = runFromChords(f.input.chords, f.input.ppq, 4, 4, toOptions(f.input.options));
      expect(result.names).toEqual(f.expected.names);
      expect(result.voicings).toEqual(f.expected.voicings);
      expect(result.events.map((e) => [e.pitch, e.time, e.length])).toEqual(f.expected.events.map(([p, t, l]) => [p, t, l]));
      result.events.forEach((e, i) => expect(e.velocity).toBeCloseTo(f.expected.events[i][3], 9));
      expect(bassFromChords(f.input.chords)).toEqual(f.expected.bass);
    });
  }
});

describe("MIDI files", () => {
  it("round-trips notes, PPQ, time signature and tempo", () => {
    const notes = [
      { pitch: 45, time: 0, length: 384, velocity: 0.8 },
      { pitch: 57, time: 0, length: 192, velocity: 0.5 },
      { pitch: 41, time: 384, length: 96, velocity: 1 },
    ];
    const file = readMidi(writeMidi(notes, { ppq: 480, tsnum: 6, tsden: 8, bpm: 128 }));
    expect(file.ppq).toBe(480);
    expect([file.tsnum, file.tsden, file.bpm]).toEqual([6, 8, 128]);
    expect(file.notes).toEqual([
      [45, 0, 384],
      [57, 0, 192],
      [41, 384, 96],
    ]);
  });

  it("rejects files that are not MIDI", () => {
    expect(() => readMidi(new TextEncoder().encode("hello world"))).toThrow("Not a MIDI file");
  });

  it("reads running status and note-on with velocity 0 as note-off", () => {
    const track = [0x00, 0x90, 36, 100, 0x60, 36, 0, 0x00, 38, 90, 0x60, 38, 0, 0x00, 0xff, 0x2f, 0x00];
    const bytes = new Uint8Array([
      0x4d, 0x54, 0x68, 0x64, 0, 0, 0, 6, 0, 0, 0, 1, 0, 96,
      0x4d, 0x54, 0x72, 0x6b, 0, 0, 0, track.length, ...track,
    ]);
    expect(readMidi(bytes).notes).toEqual([
      [36, 0, 96],
      [38, 96, 96],
    ]);
  });
});

describe("Basic style", () => {
  const SCALES: Record<string, number[]> = { major: [0, 2, 4, 5, 7, 9, 11], minor: [0, 2, 3, 5, 7, 8, 10] };
  it("uses only the key's major and minor chords, in every key", () => {
    for (let tonic = 0; tonic < 12; tonic++) {
      for (const mode of ["major", "minor"]) {
        const scale = new Set(SCALES[mode].map((s) => (tonic + s) % 12));
        const degrees = [0, 4, 5, 3, 1, 6, 2, 0];
        const notes: RawNote[] = degrees.map((d, i) => [36 + ((tonic + SCALES[mode][d]) % 12), i * 192, 192]);
        notes[3] = [notes[3][0] + 1, notes[3][1], notes[3][2]]; // one note outside the key
        const result = run(notes, 96, 4, 4, new Options({ style: "Basic", spice: 1, extensions: "9ths", strictKey: false, keyRoot: tonic, keyMode: mode }));
        expect(result.chords.every((c) => c.quality === "maj" || c.quality === "min")).toBe(true);
        // in the key, and on the bass note whenever the key has a major or minor chord there
        result.segments.forEach((seg, i) => {
          const pc = seg.anchor % 12;
          const triad = scale.has(pc) && scale.has((pc + 7) % 12) && (scale.has((pc + 3) % 12) || scale.has((pc + 4) % 12));
          if (triad) expect(result.chords[i].root).toBe(pc);
          else expect([0, 5, 7]).toContain((result.chords[i].root - tonic + 12) % 12);
        });
        expect(result.events.every((e) => scale.has(e.pitch % 12))).toBe(true);
        expect(result.voicings.every((v) => v.length === 3)).toBe(true);
      }
    }
  });
});
