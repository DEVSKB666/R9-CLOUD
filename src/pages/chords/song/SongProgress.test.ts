import { describe, expect, it } from "vitest";
import { creep, songJobCeiling, songJobFraction } from "./useSongChords";

describe("listening meter", () => {
  it("keeps moving inside a step, never past it, never back", () => {
    const job = { jobId: "1", stage: "chords" as const, done: 0, total: 2 };
    const done = songJobFraction(job);
    const ceiling = songJobCeiling(job);
    expect(ceiling).toBeCloseTo(0.44);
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
