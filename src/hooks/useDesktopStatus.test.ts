import { act, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useDesktopStatus } from "./useDesktopStatus";
import { call } from "../lib/api";

vi.mock("@tauri-apps/api/core", () => ({ isTauri: () => true }));
vi.mock("../lib/api", () => ({ call: vi.fn(), isUiPreview: false }));

it("shows cloud maintenance and announcements, marks them read, and updates on focus", async () => {
  localStorage.clear();
  const announcement = { id: "announcement-1", title: "Library news", body: "New packs", kind: "announcement", createdAt: 100 };
  const request = vi.mocked(call);
  request.mockResolvedValue({
    maintenance: { enabled: true, message: "Scheduled work" },
    announcements: [announcement],
    supportEmail: "",
  });
  const { result } = renderHook(useDesktopStatus);
  await waitFor(() => expect(result.current.maintenance?.message).toBe("Scheduled work"));
  expect(result.current.announcements[0]?.read).toBe(false);
  act(() => result.current.markAnnouncementsRead());
  expect(result.current.announcements[0]?.read).toBe(true);

  request.mockResolvedValue({
    maintenance: { enabled: false, message: "" },
    announcements: [{ ...announcement, id: "announcement-2", createdAt: 200 }, announcement],
    supportEmail: "",
  });
  act(() => window.dispatchEvent(new Event("focus")));
  await waitFor(() => expect(result.current.maintenance?.enabled).toBe(false));
  expect(result.current.announcements.map((item) => item.read)).toEqual([false, true]);
});
