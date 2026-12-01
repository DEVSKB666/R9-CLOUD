import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { paintWaveform } from "./WaveCanvas";
import { Waveform } from "./Waveform";
import type { WaveformLevelV4 } from "../../hooks/waveforms";

const level: WaveformLevelV4 = {
  bins: 4,
  min: [[-127, -64, 0, -10], [-100, -50, 0, -5]],
  max: [[127, 64, 0, 10], [100, 50, 0, 5]],
  rms: [[200, 100, 0, 20], [180, 90, 0, 10]],
  bands: [[255, 0, 0], [0, 255, 0], [0, 0, 0], [0, 0, 255]],
};

it("paints a peak envelope and RMS body per column, coloured by frequency band", () => {
  const fills: { style: string; h: number }[] = [];
  const ctx = {
    clearRect: vi.fn(),
    fillRect: vi.fn((_x: number, _y: number, _w: number, h: number) => fills.push({ style: ctx.fillStyle, h })),
    fillStyle: "",
  } as unknown as CanvasRenderingContext2D & { fillStyle: string };
  paintWaveform(ctx, level, 4, 100, 1, false);
  expect(fills).toHaveLength(8); // envelope + body for 4 columns
  expect(fills[0].style).toBe("rgba(139,123,255,0.45)"); // low band → violet
  expect(fills[3].style).toBe("rgba(255,178,63,1)"); // mid band → amber body
  expect(fills[0].h).toBeGreaterThan(fills[4].h); // loud first column taller than silent third
});

it("scrubs continuously while dragging and commits the seek on release", () => {
  let frames: FrameRequestCallback[] = [];
  const flush = () => { const run = frames; frames = []; run.forEach((cb) => cb(0)); };
  const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => { frames.push(cb); return frames.length; });
  const onScrub = vi.fn();
  const onSeek = vi.fn();
  render(<Waveform values={[0.5, 0.5]} large duration={10} onSeek={onSeek} onScrub={onScrub} />);
  const slider = screen.getByRole("slider");
  slider.getBoundingClientRect = () => ({ left: 0, width: 100, top: 0, height: 40, right: 100, bottom: 40, x: 0, y: 0, toJSON: () => ({}) });
  fireEvent.pointerDown(slider, { button: 0, pointerId: 1, clientX: 10 });
  flush();
  fireEvent.pointerMove(slider, { pointerId: 1, clientX: 40 });
  fireEvent.pointerMove(slider, { pointerId: 1, clientX: 55 }); // same frame: coalesced
  flush();
  fireEvent.pointerMove(slider, { pointerId: 1, clientX: 70 });
  flush();
  expect(onScrub.mock.calls.map(([v]) => v)).toEqual([0.1, 0.55, 0.7]);
  expect(onSeek).not.toHaveBeenCalled();
  fireEvent.pointerUp(slider, { pointerId: 1, clientX: 75 });
  expect(onSeek).toHaveBeenCalledWith(0.75);
  raf.mockRestore();
});
