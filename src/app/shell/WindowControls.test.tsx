import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { detectPlatform } from "./nativeFeel";
import { WindowControls } from "./WindowControls";

const win = vi.hoisted(() => ({
  minimize: vi.fn(),
  toggleMaximize: vi.fn(),
  close: vi.fn(),
  isMaximized: vi.fn(async () => false),
  onResized: vi.fn(async () => () => {}),
}));
vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => win }));
vi.mock("./nativeFeel", () => ({ detectPlatform: vi.fn() }));

afterEach(() => vi.clearAllMocks());

it("gives Windows its own minimize, maximize and close", async () => {
  vi.mocked(detectPlatform).mockReturnValue("windows");
  render(<WindowControls />);
  fireEvent.click(screen.getByRole("button", { name: "ย่อ" }));
  fireEvent.click(screen.getByRole("button", { name: "ขยายเต็มจอ" }));
  fireEvent.click(screen.getByRole("button", { name: "ปิด" }));
  await vi.waitFor(() => expect(win.close).toHaveBeenCalled());
  expect(win.minimize).toHaveBeenCalled();
  expect(win.toggleMaximize).toHaveBeenCalled();
});

it("leaves macOS to its traffic lights", () => {
  vi.mocked(detectPlatform).mockReturnValue("mac");
  const { container } = render(<WindowControls />);
  expect(container.innerHTML).toBe("");
});
