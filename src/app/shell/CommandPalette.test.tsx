import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CommandPalette, fuzzyScore } from "./CommandPalette";

const workspace = (overrides = {}) => ({
  navigate: vi.fn(), sync: vi.fn(), openPack: vi.fn(), play: vi.fn(), choose: vi.fn(), notify: vi.fn(),
  packs: [{ id: "p1", name: "Lonely Studios History", count: 1034 }],
  session: { authenticated: true, role: "customer" },
  ...overrides,
}) as never;

it("scores contiguous matches above scattered ones and rejects non-matches", () => {
  expect(fuzzyScore("sett", "Settings")).toBeGreaterThan(fuzzyScore("stg", "Settings"));
  expect(fuzzyScore("xyz", "Settings")).toBe(-1);
});

it("filters with the keyboard and runs the selected command", () => {
  const w = workspace();
  const onClose = vi.fn();
  render(<CommandPalette w={w} open onClose={onClose} onSignIn={vi.fn()} />);
  const input = screen.getByRole("textbox", { name: /Command palette|แถบคำสั่ง/ });
  fireEvent.change(input, { target: { value: "lonely" } });
  expect(screen.getByRole("option", { name: /Lonely Studios History/ })).toBeTruthy();
  fireEvent.keyDown(input, { key: "Enter" });
  expect((w as unknown as { openPack: ReturnType<typeof vi.fn> }).openPack).toHaveBeenCalledWith("p1");
  expect(onClose).toHaveBeenCalled();
});

it("only offers owner actions to the owner", () => {
  render(<CommandPalette w={workspace()} open onClose={vi.fn()} onSignIn={vi.fn()} />);
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "owner" } });
  expect(screen.queryByRole("option", { name: /Open Admin Web|เปิด Admin Web/ })).toBeNull();
});
