import { describe, expect, it } from "vitest";
import { midiToHz, noteByHz, noteByName } from "./note";

describe("notes", () => {
  it("gives frequency, MIDI number and the name FL Studio shows", () => {
    expect(noteByName("A4")).toMatchObject({ note: "A4", midi: 69, hz: 440, flName: "A5" });
    expect(noteByName("C4")).toMatchObject({ midi: 60, hz: 261.63, flName: "C5" });
    expect(noteByName("Bb1")).toMatchObject({ note: "Bb1", midi: 34, hz: 58.27 });
    expect(noteByName("f#2")).toMatchObject({ note: "F#2", midi: 42, hz: 92.5 });
  });

  it("puts a note without an octave where 808s sit", () => {
    const f = noteByName("F")!;
    expect(f.note).toBe("F1");
    expect(f.hz).toBe(43.65);
    expect(f.octaves).toHaveLength(7);
    expect(f.octaves[2]).toEqual({ note: "F2", hz: 87.31 });
  });

  it("keeps enharmonic notes in their octave", () => {
    expect(noteByName("Cb4")!.midi).toBe(59);
    expect(noteByName("B#3")!.midi).toBe(60);
  });

  it("names the note nearest a frequency and how far off it is", () => {
    expect(noteByHz(440)).toMatchObject({ note: "A4", cents: 0, askedHz: 440 });
    expect(noteByHz(50)).toMatchObject({ note: "G1", hz: 49, cents: 35 });
    expect(noteByHz(55)).toMatchObject({ note: "A1", cents: 0, periodMs: 18.18 });
    expect(midiToHz(57)).toBe(220);
  });

  it("refuses what is not a note", () => {
    for (const bad of ["H2", "", "A44", "Am", "C#m"]) expect(noteByName(bad), bad).toBeNull();
    expect(noteByName("B9")).toBeNull();
    expect(noteByHz(0)).toBeNull();
    expect(noteByHz(NaN)).toBeNull();
  });
});
