import { describe, expect, it } from "vitest";
import { runFromChords } from "../../../lib/chords/engine";
import { beatAt, chordAt, chordName, songKey, chordsForFl, meter, secondsAt, toBars, withChord, type ChordSpan, type Transcript } from "./songChart";

/** 120 bpm, a bar every 2 s from 0.5 s, chords Am F C G one bar each, twice. */
function song(): Transcript {
  const beats = Array.from({ length: 33 }, (_, i) => 0.5 + i * 0.5);
  const downbeats = beats.filter((_, i) => i % 4 === 0);
  const roots: [number, string][] = [[9, "min"], [5, "maj"], [0, "maj"], [7, "maj"]];
  const chords: ChordSpan[] = [{ start: 0, end: 0.5, label: "N", root: null, quality: null, bass: null }];
  for (let bar = 0; bar < 8; bar++) {
    const [root, quality] = roots[bar % 4];
    chords.push({ start: 0.5 + bar * 2 + 0.03, end: 0.5 + (bar + 1) * 2 + 0.03, label: "", root, quality, bass: null });
  }
  return { duration: 16.6, bpm: 120, beats, downbeats, chords };
}

describe("song chord chart", () => {
  it("maps seconds to beats and back", () => {
    const { beats } = song();
    expect(beatAt(0.5, beats)).toBe(0);
    expect(beatAt(1.25, beats)).toBeCloseTo(1.5);
    expect(beatAt(0, beats)).toBeCloseTo(-1);
    expect(beatAt(17.5, beats)).toBeCloseTo(34);
    for (const b of [-1, 0, 2.5, 31.2, 40]) expect(beatAt(secondsAt(b, beats), beats)).toBeCloseTo(b);
  });

  it("finds 4/4 bars on the downbeats", () => {
    expect(meter(song())).toEqual({ perBar: 4, first: 0 });
    const waltz = song();
    waltz.downbeats = waltz.beats.filter((_, i) => i % 3 === 1);
    expect(meter(waltz)).toEqual({ perBar: 3, first: -2 });
  });

  it("lays the chords in bars with their names", () => {
    const bars = toBars(song());
    expect(bars.slice(0, 5).map((b) => b.chords.map((c) => c.name))).toEqual([["Am"], ["F"], ["C"], ["G"], ["Am"]]);
    expect(bars[0].chords[0].at).toBe(0);
  });

  it("names chords like the app does", () => {
    expect(chordName({ root: 0, quality: "maj", bass: 7 })).toBe("C/G");
    expect(chordName({ root: 1, quality: "m7", bass: null }, true)).toBe("Dbm7");
    expect(chordName({ root: null, quality: null, bass: null })).toBe("N.C.");
  });

  it("gives FL the chords in beats from the chosen bar, on the beat", () => {
    const t = song();
    const bars = toBars(t);
    const chords = chordsForFl(t, bars, 1, 3);
    expect(chords).toEqual([
      [0, 4, 5, "maj", null],
      [4, 8, 0, "maj", null],
      [8, 12, 7, "maj", null],
    ]);
    const all = chordsForFl(t, bars, 0, bars.length - 1);
    expect(all.length).toBe(8);
    expect(runFromChords(all.map(([s, e, r, q, b]) => [s * 96, e * 96, r, q, b])).names.map(([, n]) => n).slice(0, 4)).toEqual(["Am", "F", "C", "G"]);
  });

  it("an edit replaces one chord and keeps the rest", () => {
    const t = song();
    const next = withChord(t.chords, 1, 2, "m7");
    expect(next[1]).toMatchObject({ root: 2, quality: "m7", label: "D:min7" });
    expect(next[2]).toBe(t.chords[2]);
    expect(withChord(t.chords, 1, null, null)[1].label).toBe("N");
  });

  it("finds the key and scale from the chords", () => {
    const am = songKey(song().chords);
    expect(am?.name).toBe("A minor");
    expect(am?.notes).toEqual(["A", "B", "C", "D", "E", "F", "G"]);
    const span = (root: number, quality: string, start: number, end: number) => ({ start, end, label: "", root, quality, bass: null });
    // C G Am F, living on C: C major
    const pop = [span(0, "maj", 0, 4), span(7, "maj", 4, 6), span(9, "min", 6, 8), span(5, "maj", 8, 10), span(0, "maj", 10, 14)];
    expect(songKey(pop)?.name).toBe("C major");
    // Bm G D A on Bm (the pattern 266 song): B minor
    const bm = [span(11, "min", 0, 4), span(7, "maj", 4, 6), span(2, "maj", 6, 8), span(9, "maj", 8, 10), span(11, "min", 10, 14)];
    expect(songKey(bm)?.name).toBe("B minor");
    expect(songKey([])).toBeNull();
    expect(chordAt(pop, 5)).toBe(1);
  });
});
