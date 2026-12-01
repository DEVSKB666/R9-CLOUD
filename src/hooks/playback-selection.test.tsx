import { act, render, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { beginPlaybackSelection, failPlaybackSelection, getPlayback, usePlayback } from "./playback";
import { call } from "../lib/api";
vi.mock("../lib/api", () => ({ call: vi.fn() }));
it("an old in-flight poll cannot replace a newer selected sample", async () => {
  let resolveOld!: (value: unknown) => void;
  vi.mocked(call).mockImplementationOnce(() => new Promise(resolve => { resolveOld = resolve; }));
  vi.mocked(call).mockResolvedValue({ sampleId: "C", playing: true, state: "playing", position: 1, duration: 2 });
  let selected = "";
  function View() { selected = usePlayback().sampleId; return null; }
  const view = render(<View />);
  act(() => { beginPlaybackSelection("A"); beginPlaybackSelection("B"); beginPlaybackSelection("C"); });
  await act(async () => { resolveOld({ sampleId: "A", playing: true, position: 0, duration: 2 }); });
  expect(selected).toBe("C");
  await waitFor(() => expect(call).toHaveBeenCalledTimes(2));
  expect(selected).toBe("C");
  view.unmount();
});

it("a failed old request for the same sample cannot replace its retry", () => {
  const first = beginPlaybackSelection("same");
  const retry = beginPlaybackSelection("same");
  failPlaybackSelection("same", first);
  expect(getPlayback().state).toBe("connecting");
  failPlaybackSelection("same", retry);
  expect(getPlayback().state).toBe("error");
});
