import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { controlPlayback, usePlayback } from "../../hooks/playback";
import type { Workspace } from "../../hooks/useWorkspace";
import type { PlaybackIssue, Sample } from "../../lib/types";
import { Player } from "./Player";
import type { Delivery } from "./SoundActions";

vi.mock("../../hooks/playback", () => ({ usePlayback: vi.fn(), controlPlayback: vi.fn() }));

it.each<[PlaybackIssue, string]>([
  ["auth", "เข้าสู่ระบบจากเมนูบัญชีเพื่อฟังเสียง"],
  ["access", "บัญชีของคุณไม่มีสิทธิ์ฟังเสียงนี้"],
  ["service", "บริการฟังเสียงบนคลาวด์ยังไม่พร้อมใช้งาน"],
  ["output", "อุปกรณ์เล่นเสียงไม่พร้อม เชื่อมต่ออุปกรณ์แล้วกดเล่นอีกครั้ง"],
])("announces %s on the player and lets the selected sound retry", (errorKind, message) => {
  const sound = { id: "sound", name: "Fixture", color: "mint", pack: "Test", waveform: [] } as unknown as Sample;
  const toggle = vi.fn();
  vi.mocked(usePlayback).mockReturnValue({
    sampleId: sound.id, state: "error", playing: false, looping: false,
    position: 0, duration: 0, volume: 0.75, error: "private details", errorKind,
  });
  const w = { samples: [sound], getSample: () => sound, toggle, fail: vi.fn() } as unknown as Workspace;
  render(<Player w={w} delivery={{ transfers: {} } as Delivery} />);
  expect(screen.getByRole("alert").textContent).toBe(message);
  expect(screen.queryByText("private details")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "ลองเล่นอีกครั้ง" }));
  expect(toggle).toHaveBeenCalledWith(sound);
});

it("resumes at the requested position after a streaming timeout", () => {
  const sound = { id: "sound", name: "Fixture", color: "mint", pack: "Test", waveform: [] } as unknown as Sample;
  vi.mocked(usePlayback).mockReturnValue({ sampleId: sound.id, state: "error", playing: false, looping: false,
    position: 4, duration: 8, volume: 0.75, error: "timeout", errorKind: "timeout" });
  vi.mocked(controlPlayback).mockResolvedValue(undefined);
  const toggle = vi.fn();
  const w = { samples: [sound], getSample: () => sound, toggle, fail: vi.fn() } as unknown as Workspace;
  render(<Player w={w} delivery={{ transfers: {} } as Delivery} />);
  fireEvent.click(screen.getByRole("button", { name: "ลองเล่นอีกครั้ง" }));
  expect(controlPlayback).toHaveBeenCalledWith("play", undefined);
  expect(toggle).not.toHaveBeenCalled();
});
