import { act, render, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useSamplePlayback } from "./playback";
import { call } from "../lib/api";
vi.mock("../lib/api", () => ({ call: vi.fn() }));
it("playhead polling rerenders the active waveform without rerendering unrelated rows", async () => {
  let position = 0;
  vi.mocked(call).mockImplementation(async () => ({
    playing: true,
    looping: false,
    position,
    duration: 8,
    volume: 0.75,
    sampleId: "active",
    error: null,
  }));
  let active = 0,
    inactive = 0;
  function Active() {
    active++;
    const s = useSamplePlayback("active");
    return <span>{s.progress}</span>;
  }
  function Inactive() {
    inactive++;
    useSamplePlayback("other");
    return <span>other</span>;
  }
  const { unmount } = render(
    <>
      <Active />
      <Inactive />
    </>,
  );
  await waitFor(() => expect(active).toBeGreaterThan(1));
  const initial = inactive;
  position = 3;
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 155));
  });
  expect(active).toBeGreaterThan(2);
  expect(inactive).toBe(initial);
  unmount();
});
