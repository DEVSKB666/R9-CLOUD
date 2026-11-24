import { act, renderHook } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { useWindowLayout } from "./useWindowLayout";
const win = vi.hoisted(() => ({
  scaleFactor: vi.fn(),
  innerSize: vi.fn(),
  setSize: vi.fn(),
  setMinSize: vi.fn(),
}));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
beforeEach(() => {
  Object.defineProperty(window, "innerWidth", {
    configurable: true,
    value: 1280,
  });
  Object.defineProperty(window.screen, "availWidth", {
    configurable: true,
    value: 1920,
  });
  Object.defineProperty(window.screen, "availHeight", {
    configurable: true,
    value: 1080,
  });
  win.scaleFactor.mockResolvedValue(2);
  win.innerSize.mockResolvedValue({
    toLogical: () => ({ width: 1280, height: 800 }),
  });
  win.setSize.mockResolvedValue(undefined);
  win.setMinSize.mockResolvedValue(undefined);
});
it("lowers the native minimum before entering Companion and restores the old size on exit", async () => {
  const { result } = renderHook(useWindowLayout);
  await act(async () => result.current.toggleCompanion());
  expect(result.current.companion).toBe(true);
  expect(win.setMinSize).toHaveBeenNthCalledWith(
    1,
    expect.objectContaining({ width: 420, height: 480 }),
  );
  expect(win.setSize).toHaveBeenNthCalledWith(
    1,
    expect.objectContaining({ width: 460, height: 600 }),
  );
  expect(win.setMinSize.mock.invocationCallOrder[0]).toBeLessThan(
    win.setSize.mock.invocationCallOrder[0],
  );
  await act(async () => result.current.toggleCompanion());
  expect(result.current.companion).toBe(false);
  expect(win.setSize).toHaveBeenNthCalledWith(
    2,
    expect.objectContaining({ width: 1280, height: 800 }),
  );
  expect(win.setMinSize).toHaveBeenNthCalledWith(
    2,
    expect.objectContaining({ width: 760, height: 560 }),
  );
});
it("clamps the restored window size when returning on a smaller screen", async () => {
  const { result } = renderHook(useWindowLayout);
  await act(async () => result.current.toggleCompanion());
  Object.defineProperty(window.screen, "availWidth", {
    configurable: true,
    value: 1024,
  });
  Object.defineProperty(window.screen, "availHeight", {
    configurable: true,
    value: 768,
  });
  await act(async () => result.current.toggleCompanion());
  expect(win.setSize).toHaveBeenLastCalledWith(
    expect.objectContaining({ width: 1000, height: 744 }),
  );
});
