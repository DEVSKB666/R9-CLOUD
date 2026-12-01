import { afterEach, expect, it, vi } from "vitest";
import { call } from "../lib/api";
import { warmSample, cancelWarmSample } from "./playback";
vi.mock("../lib/api", () => ({ call: vi.fn().mockResolvedValue(undefined) }));
afterEach(() => { cancelWarmSample(); vi.useRealTimers(); vi.clearAllMocks(); });
it("prepares only the latest intended sample and coalesces focus with hover", async () => {
  vi.useFakeTimers();
  warmSample("passed-over");
  await vi.advanceTimersByTimeAsync(60);
  warmSample("chosen");
  warmSample("chosen");
  await vi.advanceTimersByTimeAsync(120);
  expect(call).toHaveBeenCalledTimes(1);
  expect(call).toHaveBeenCalledWith("warm_preview", { id: "chosen" });
});
it("leaving a row before the intent delay sends no audio request", async () => {
  vi.useFakeTimers();
  warmSample("passed-over");
  cancelWarmSample();
  await vi.advanceTimersByTimeAsync(150);
  expect(call).not.toHaveBeenCalled();
});
