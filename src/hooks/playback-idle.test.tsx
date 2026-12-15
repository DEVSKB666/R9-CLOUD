import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { beginPlaybackSelection, usePlayback } from "./playback";
import { call } from "../lib/api";
vi.mock("../lib/api", () => ({ call: vi.fn() }));

const status = (over = {}) => ({ playing: false, looping: false, position: 0, duration: 8, volume: 0.75, sampleId: "a", error: null, ...over });
function Probe() {
  usePlayback();
  return null;
}
const polls = () => vi.mocked(call).mock.calls.filter(([name]) => name === "playback_status").length;
const during = async (ms: number) => {
  const before = polls();
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  return polls() - before;
};
beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

it("asks the player rarely while nothing plays, and often as soon as a sound is picked", async () => {
  vi.mocked(call).mockImplementation(async () => status());
  const { unmount } = render(<Probe />);
  await during(1500);
  expect(await during(3000)).toBeLessThanOrEqual(3);

  vi.mocked(call).mockImplementation(async () => status({ playing: true, sampleId: "b" }));
  beginPlaybackSelection("b");
  expect(await during(600)).toBeGreaterThanOrEqual(4);

  vi.mocked(call).mockImplementation(async () => status({ sampleId: "b" }));
  await during(1500);
  expect(await during(3000)).toBeLessThanOrEqual(3);
  unmount();
  expect(await during(3000)).toBe(0);
});
