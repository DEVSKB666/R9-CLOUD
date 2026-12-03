import { describe, expect, it } from "vitest";
import { runFromChords } from "../../../lib/chords/engine";
import { beatAt, chartKey, degreeOf, chordAt, chordName, chordsForFl, chordsInKey, fillBeats, flTempo, keyInfo, meter, secondsAt, songKey, timeline, toBars, unsure, withChord, withGuess, type ChordSpan, type Transcript } from "./songChart";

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

  /** Everything (Dabin): 160 BPM, a downbeat at 0.3 s, C F Am G a bar each. */
  function steady(): Transcript {
    const spb = 60 / 160;
    const roots: [number, string][] = [[0, "maj"], [5, "maj"], [9, "min"], [7, "maj"]];
    const chords: ChordSpan[] = [];
    for (let bar = 0; bar < 64; bar++) {
      const [root, quality] = roots[bar % 4];
      // the model's chord changes land up to 60 ms off the beat
      chords.push({ start: 0.3 + bar * 4 * spb + 0.04, end: 0.3 + (bar + 1) * 4 * spb + 0.04, label: "", root, quality, bass: null });
    }
    // a breakdown: the beat model found no beats from 30 s to 40 s
    const beats = Array.from({ length: 400 }, (_, k) => 0.3 + k * spb).filter((t) => t < 30 || t > 40);
    return { duration: 97, bpm: 160, beats, downbeats: [], chords, grid: { bpm: 160, offset: 0.3, perBar: 4, steady: true }, key: { tonic: 0, minor: false } };
  }

  it("lays bars on the steady grid, through a breakdown", () => {
    const t = steady();
    const time = timeline(t);
    expect(time.steady).toBe(true);
    expect(time.zero).toBeCloseTo(-0.8);
    const bars = toBars(t);
    // bar 1 is the 0.8 beats before the first downbeat (long enough to keep)
    expect(bars[0].start).toBe(0);
    expect(bars[1].start).toBeCloseTo(0.3);
    // every bar after the breakdown still holds its own chord
    const names = bars.slice(1, 65).map((b) => b.chords.find((c) => !c.carried)?.name);
    expect(names.every((n, i) => n === ["C", "F", "Am", "G"][i % 4])).toBe(true);
  });

  it("gives FL beats from the song's start, on the grid", () => {
    const t = steady();
    const bars = toBars(t);
    const all = chordsForFl(t, bars, 0, bars.length - 1);
    // the first chord starts on the first downbeat: 0.3 s = 0.8 beats into the clip
    expect(all[0][0]).toBeCloseTo(0.8);
    expect(all[0][1]).toBeCloseTo(4.8);
    // bar 40 (after the breakdown) starts 39 bars later, exactly
    expect(all[39][0]).toBeCloseTo(0.8 + 39 * 4);
    expect(flTempo(t)).toBe(160);
    // from a later bar: from that bar's downbeat
    const loop = chordsForFl(t, bars, 9, 12);
    expect(loop[0].slice(0, 3)).toEqual([0, 4, 0]);
    expect(loop.length).toBe(4);
  });

  it("puts back the beats a breakdown leaves out", () => {
    expect(fillBeats([0, 0.5, 1, 2.5, 3])).toEqual([0, 0.5, 1, 1.5, 2, 2.5, 3]);
  });

  it("knows the key, its chords and the chords to check", () => {
    const t = steady();
    expect(chartKey(t)?.name).toBe("C major");
    expect(keyInfo(2, true).notes).toEqual(["D", "E", "F", "G", "A", "Bb", "C"]);
    const names = chordsInKey(keyInfo(9, true)).map((g) => chordName(g));
    expect(names).toEqual(expect.arrayContaining(["Am", "C", "Dm", "E", "E7", "F", "G", "Bdim"]));
    expect(names).not.toContain("D");
    const flagged: ChordSpan = { ...t.chords[0], confidence: 0.3, heard: { label: "D:maj", root: 2, quality: "maj", bass: null } };
    expect(unsure(flagged)).toBe(true);
    expect(unsure(t.chords[0])).toBe(false);
    const fixed = withGuess([flagged], 0, flagged.heard!);
    expect(fixed[0]).toMatchObject({ root: 2, quality: "maj", confidence: 1, heard: null });
    expect(unsure(withChord([flagged], 0, 0, "maj")[0])).toBe(false);
  });

  it("names each chord's place in the key", () => {
    const c = keyInfo(0, false);
    expect(degreeOf({ root: 0, quality: "maj" }, c)).toEqual({ degree: 1, numeral: "I" });
    expect(degreeOf({ root: 9, quality: "min" }, c)).toEqual({ degree: 6, numeral: "vi" });
    expect(degreeOf({ root: 7, quality: "7" }, c)).toEqual({ degree: 5, numeral: "V7" });
    expect(degreeOf({ root: 11, quality: "dim" }, c).numeral).toBe("vii°");
    expect(degreeOf({ root: 1, quality: "maj" }, c).degree).toBeNull();
    expect(degreeOf({ root: 4, quality: "maj" }, keyInfo(9, true))).toEqual({ degree: 5, numeral: "V" });
  });
});
