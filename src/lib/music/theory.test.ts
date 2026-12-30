import { describe, expect, it } from "vitest";
import { chordPcs, scalePcs } from "../chords/theory";
import { makeProgression, styleFor } from "./progression";
import {
  barsIn,
  camelot,
  camelotLabel,
  chordFacts,
  compatibleKeys,
  delayTable,
  diatonicChords,
  keyLabel,
  parallelKey,
  parseMusicKey,
  relativeKey,
  scaleNotes,
  semitonesBetween,
  stretch,
  tempoFacts,
  transposeChord,
} from "./theory";

const key = (text: string) => parseMusicKey(text)!;

describe("keys", () => {
  it("reads the ways producers write a key", () => {
    expect(key("A minor")).toEqual({ tonic: 9, mode: "minor" });
    expect(key("F#m")).toEqual({ tonic: 6, mode: "minor" });
    expect(key("Bb major")).toEqual({ tonic: 10, mode: "major" });
    expect(key("C")).toEqual({ tonic: 0, mode: "major" });
    expect(key("d dorian")).toEqual({ tonic: 2, mode: "dorian" });
    expect(key("8A")).toEqual({ tonic: 9, mode: "minor" });
    expect(key("12B")).toEqual({ tonic: 4, mode: "major" });
    for (const bad of ["H minor", "13A", "", "minor", "C purple"]) expect(parseMusicKey(bad)).toBeNull();
  });

  it("spells scales the way the key is written", () => {
    expect(scaleNotes(key("A minor"))).toEqual(["A", "B", "C", "D", "E", "F", "G"]);
    expect(scaleNotes(key("F major"))).toEqual(["F", "G", "A", "Bb", "C", "D", "E"]);
    expect(scaleNotes(key("E major"))).toEqual(["E", "F#", "G#", "A", "B", "C#", "D#"]);
    expect(keyLabel(key("Bb major"))).toBe("Bb major");
  });

  it("knows every key's place on the Camelot wheel", () => {
    const wheel: [string, string][] = [
      ["C major", "8B"], ["A minor", "8A"], ["G major", "9B"], ["E minor", "9A"], ["D major", "10B"], ["F major", "7B"],
      ["D minor", "7A"], ["B major", "1B"], ["G# minor", "1A"], ["E major", "12B"], ["C# minor", "12A"], ["F# major", "2B"],
    ];
    for (const [name, code] of wheel) expect(camelotLabel(camelot(key(name))!)).toBe(code);
    expect(camelot(key("D dorian"))).toBeNull();
  });

  it("finds the keys that mix with A minor", () => {
    const codes = compatibleKeys(key("A minor")).map((n) => `${n.code} ${keyLabel(n.key)}`);
    expect(codes).toEqual(["8A A minor", "7A D minor", "9A E minor", "8B C major"]);
    // The wheel wraps from 12 to 1.
    expect(compatibleKeys(key("1B")).map((n) => n.code)).toEqual(["1B", "12B", "2B", "1A"]);
  });

  it("gives relative and parallel keys", () => {
    expect(keyLabel(relativeKey(key("C major"))!)).toBe("A minor");
    expect(keyLabel(relativeKey(key("F# minor"))!)).toBe("A major");
    expect(keyLabel(parallelKey(key("C minor"))!)).toBe("C major");
    expect(semitonesBetween(key("C major"), key("D major"))).toBe(2);
    expect(semitonesBetween(key("C major"), key("A minor"))).toBe(-3);
  });

  it("builds the chords of a key", () => {
    expect(diatonicChords(key("C major")).map((c) => `${c.degree} ${c.name}`)).toEqual(["I C", "ii Dm", "iii Em", "IV F", "V G", "vi Am", "vii° Bdim"]);
    expect(diatonicChords(key("A minor")).map((c) => c.name)).toEqual(["Am", "Bdim", "C", "Dm", "Em", "F", "G"]);
    expect(diatonicChords(key("C major"), true).map((c) => c.name)).toEqual(["Cmaj7", "Dm7", "Em7", "Fmaj7", "G7", "Am7", "Bm7b5"]);
  });
});

describe("chords", () => {
  it("names the notes of a chord", () => {
    expect(chordFacts("Am7")).toMatchObject({ name: "Am7", notes: ["A", "C", "E", "G"], intervals: ["1", "b3", "5", "b7"] });
    expect(chordFacts("Cmaj7/E")).toMatchObject({ notes: ["C", "E", "G", "B"], bass: 4, name: "Cmaj7/E" });
    expect(chordFacts("F#m7b5")!.notes).toEqual(["F#", "A", "C", "E"]);
    expect(chordFacts("Bbadd9")!.notes).toEqual(["Bb", "D", "F", "C"]);
    expect(chordFacts("Csus4")!.notes).toEqual(["C", "F", "G"]);
    expect(chordFacts("X7")).toBeNull();
    expect(chordFacts("Cblah")).toBeNull();
  });

  it("transposes", () => {
    expect(transposeChord("Am7", 2)).toBe("Bm7");
    expect(transposeChord("C/E", -1, true)).toBe("B/Eb");
    expect(transposeChord("Gm", 3, true)).toBe("Bbm");
  });
});

describe("tempo", () => {
  it("works out delay times", () => {
    const rows = Object.fromEntries(delayTable(120).map((r) => [r.note, r]));
    expect(rows["1/4"]).toEqual({ note: "1/4", straight: 500, dotted: 750, triplet: 333.33 });
    expect(rows["1/8"]!.straight).toBe(250);
    expect(rows["1/16"]!.straight).toBe(125);
    expect(delayTable(140).find((r) => r.note === "1/8")!.straight).toBe(214.29);
  });

  it("gives half time, double time, bars and stretching", () => {
    expect(tempoFacts(140)).toEqual({ bpm: 140, half: 70, double: 280, beatMs: 428.57, barSeconds: 1.714, beatHz: 2.333 });
    expect(barsIn(60, 120)).toBe(30);
    expect(stretch(120, 125)).toEqual({ from: 120, to: 125, percent: 4.17, semitones: 0.71, ratio: 0.96 });
    expect(stretch(128, 64).semitones).toBe(-12);
  });
});

describe("progressions", () => {
  it("understands style words", () => {
    expect(styleFor("lo-fi")).toBe("Lo-fi / Jazz");
    expect(styleFor("Trap")).toBe("Trap / Hip-hop");
    expect(styleFor("deep house")).toBe("House / Deep");
    expect(styleFor("future bass")).toBe("EDM / Future Bass");
    expect(styleFor("R&B / Neo-Soul")).toBe("R&B / Neo-Soul");
    expect(styleFor("something else")).toBe("Pop");
  });

  it("gives the same chords every time, one per bar, in beats for FL", () => {
    const a = makeProgression(key("D minor"), "Lo-fi / Jazz");
    const b = makeProgression(key("D minor"), "Lo-fi / Jazz");
    expect(a.symbols).toEqual(b.symbols);
    expect(a.symbols).toHaveLength(4);
    expect(a.forFl.map(([s, e]) => [s, e])).toEqual([[0, 4], [4, 8], [8, 12], [12, 16]]);
    expect(a.key).toBe("D minor");
  });

  it("never leaves the key in the Basic style", () => {
    for (const name of ["C major", "A minor", "F# minor", "Eb major"]) {
      const k = key(name);
      const scale = scalePcs(k.tonic, k.mode);
      for (const variation of [0, 1, 2, 3]) {
        const p = makeProgression(k, "Basic", variation);
        for (const chord of p.result.chords) expect([...chordPcs(chord.root, chord.quality)].every((pc) => scale.has(pc))).toBe(true);
      }
    }
  });

  it("follows the style's taste", () => {
    const lofi = makeProgression(key("C major"), "Lo-fi / Jazz");
    expect(lofi.result.chords.some((c) => ["maj7", "m7", "m9", "maj9", "9", "7", "6", "m6"].includes(c.quality))).toBe(true);
    const variations = new Set([0, 1, 2, 3].map((v) => makeProgression(key("A minor"), "Pop", v).symbols.join(" ")));
    expect(variations.size).toBeGreaterThan(1);
  });
});
