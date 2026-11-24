import { expect, it } from "vitest";
import { midiTimeline, type MidiPreview } from "./midiTimeline";

const preview = (overrides: Partial<MidiPreview> = {}): MidiPreview => ({
  ticks: 7200, ticksPerBeat: 480, tracks: [], notes: [], tempo: [], meter: [], truncated: false, ...overrides,
});

it("starts a new bar at a mid-bar meter change and draws the denominator's beat", () => {
  const roll = midiTimeline(preview({ meter: [[0, 4, 4], [1440, 7, 8], [4800, 3, 4]] }));
  expect(roll.bars).toBe(5);
  expect(roll.bar(0)).toMatchObject({ start: 0, end: 3, beat: 1 });
  expect(roll.bar(1)).toMatchObject({ start: 3, end: 6.5, numerator: 7, denominator: 8, beat: 0.5 });
  expect(roll.bar(2)).toMatchObject({ start: 6.5, end: 10 });
  expect(roll.bar(3)).toMatchObject({ start: 10, end: 13, numerator: 3 });
});

it("keeps late and fractional tempo values and prefers the conductor at a conflicting tick", () => {
  const roll = midiTimeline(preview({ tempo: [[480, 600000], [480, 500000], [1920, 487805]] }));
  expect(roll.tempoAt(0)).toBeUndefined();
  expect(roll.tempoAt(1)?.bpm).toBe(100);
  expect(roll.tempoAt(3.99)?.bpm).toBe(100);
  expect(roll.tempoAt(4)?.bpm).toBeCloseTo(123, 3);
});

it("aligns a reference with different PPQ and covers notes beyond a stale end tick", () => {
  const a = preview({ ticks: 0, notes: [{ track: 0, pitch: 60, start: 480, length: 1920 }] });
  const b = preview({ ticks: 8640, ticksPerBeat: 960 });
  expect(midiTimeline(a).bars).toBe(2);
  expect(midiTimeline(a, b).bars).toBe(3);
});
