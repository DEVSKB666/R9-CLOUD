import { describe, expect, it } from "vitest";
import { creep, songJobCeiling, songJobFraction } from "./useSongChords";

describe("listening meter", () => {
  it("keeps moving inside a step, never past it, never back", () => {
    const job = { jobId: "1", stage: "chords" as const, done: 0, total: 2 };
    const done = songJobFraction(job);
    const ceiling = songJobCeiling(job);
    expect(ceiling).toBeCloseTo(0.29);
    let shown = done;
    const seen: number[] = [];
    for (let i = 0; i < 60 * 30; i++) {
      shown = creep(shown, done, ceiling, 1 / 60); // 30 s of frames
      seen.push(shown);
    }
    expect(seen.every((v, i) => i === 0 || v >= seen[i - 1])).toBe(true);
    expect(seen[60]).toBeGreaterThan(done); // moved within a second
    expect(shown).toBeLessThan(ceiling);
    // a report arrives: it catches up quickly
    const next = { ...job, done: 1 };
    let after = shown;
    for (let i = 0; i < 30; i++) after = creep(after, Math.max(songJobFraction(next), shown), songJobCeiling(next), 1 / 60);
    expect(after).toBeGreaterThanOrEqual(songJobFraction(next) - 0.01);
  });
});

import { notesForFl, toBars, type Transcript } from "./songChart";

describe("the song's own notes for FL", () => {
  const transcript: Transcript = {
    duration: 16,
    bpm: 120,
    beats: Array.from({ length: 32 }, (_, i) => i * 0.5),
    downbeats: Array.from({ length: 8 }, (_, i) => i * 2),
    chords: [{ start: 0, end: 16, label: "C:maj", root: 0, quality: "maj", bass: null }],
    grid: { bpm: 120, offset: 0, perBar: 4, steady: true },
    played: {
      keys: [
        { start: 0.25, end: 1.0, pitch: 64, velocity: 0.8 },
        { start: 4.0, end: 5.0, pitch: 67, velocity: 0.6 },
      ],
      bass: [{ start: 0, end: 2, pitch: 36, velocity: 0.9 }],
    },
  };

  it("keeps their timing in beats from the song's start", () => {
    const bars = toBars(transcript);
    expect(notesForFl(transcript, bars, 0, bars.length - 1, "keys")).toEqual([
      [0.5, 1.5, 64, 0.8],
      [8, 2, 67, 0.6],
    ]);
    expect(notesForFl(transcript, bars, 0, bars.length - 1, "bass")).toEqual([[0, 4, 36, 0.9]]);
  });

  it("from a later bar, counts from that bar and leaves earlier notes out", () => {
    const bars = toBars(transcript);
    expect(notesForFl(transcript, bars, 2, bars.length - 1, "keys")).toEqual([[0, 2, 67, 0.6]]);
  });
});
