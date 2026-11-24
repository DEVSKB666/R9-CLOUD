import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Waveform } from "./Waveform";

it("draws separate signed peaks at their original positions without stretching a prefix", () => {
  const envelope = btoa(String.fromCharCode(0, 0, 192, 127, 0, 0));
  const { container, rerender } = render(<Waveform values={[]} envelope={envelope} coverage={0.5} />);
  const path = container.querySelector("defs path");
  expect(path?.getAttribute("d")).toContain("L20.00 4.00H40.00");
  expect(path?.getAttribute("d")).toContain("L40.00 61.68H20.00");
  expect(path?.getAttribute("d")).toContain("L40.00 50.00H60.00");
  rerender(<Waveform values={[]} envelope={envelope} coverage={0.5} progress={0.25} />);
  expect(container.querySelectorAll("defs path")).toHaveLength(1);
  expect(container.querySelectorAll("use")).toHaveLength(2);
  expect(container.querySelector("clipPath rect")?.getAttribute("width")).toBe("30");
  rerender(<Waveform values={[]} envelope={envelope} coverage={0.5} large />);
  expect(path?.getAttribute("d")).toContain("L80.00 8.00H160.00");
  expect(path?.getAttribute("d")).toContain("L160.00 50.00H240.00");
});

it("keeps upper and lower waveform lanes separate for opposite stereo peaks", () => {
  const envelope = btoa(String.fromCharCode(0, 127, 129, 0, 0, 0, 0, 0));
  const { container } = render(<Waveform values={[]} envelope={envelope} lanes={2} large />);
  const [left, right] = container.querySelectorAll("defs path");
  expect(left?.getAttribute("d")).toContain("M0.00 4.00H240.00");
  expect(right?.getAttribute("d")).toContain("M0.00 75.00H240.00");
  expect(right?.getAttribute("d")).toContain("L240.00 96.00H0.00Z");
});

it("tracks the scrub position and commits once when the pointer is released", () => {
  const seek = vi.fn();
  const { container } = render(<Waveform values={[0.6]} large progress={0.25} duration={8} onSeek={seek} />);
  const slider = screen.getByRole("slider");
  vi.spyOn(slider, "getBoundingClientRect").mockReturnValue(new DOMRect(40, 0, 200, 36));
  fireEvent.pointerDown(slider, { button: 0, pointerId: 1, clientX: 90 });
  fireEvent.pointerMove(slider, { pointerId: 1, clientX: 165 });
  expect(container.querySelector(".waveform-cursor-time")?.textContent).toBe("0:05.000");
  expect(slider.getAttribute("aria-valuenow")).toBe("63");
  expect(seek).not.toHaveBeenCalled();
  fireEvent.pointerUp(slider, { pointerId: 1, clientX: 165 });
  expect(seek).toHaveBeenCalledExactlyOnceWith(0.625);
  fireEvent.keyDown(slider, { key: "End" });
  expect(seek).toHaveBeenLastCalledWith(1);
});
