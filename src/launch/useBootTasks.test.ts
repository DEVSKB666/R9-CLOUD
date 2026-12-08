import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", async (orig) => ({ ...(await orig<typeof import("@tauri-apps/api/core")>()), isTauri: () => true }));
const call = vi.fn();
vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  call: (...args: unknown[]) => call(...args),
  remote: () => Promise.resolve({}),
}));

it("opens the saved library when the server cannot be reached", async () => {
  vi.useFakeTimers();
  const never = new Promise(() => {});
  call.mockImplementation((command: string) => {
    if (command === "get_settings") return Promise.resolve({ language: "th" });
    if (command === "library_stats") return Promise.resolve({ samples: 3 });
    if (command === "catalog_sync_progress") return Promise.resolve({ active: true, percent: 0, added: 0, known: false });
    if (command === "whats_new") return Promise.resolve({ packs: [], newSounds: 0, firstVisit: false });
    return never; // get_session and refresh_catalog: no network
  });
  const { useBootTasks, NO_SYNC_WAIT_MS } = await import("./useBootTasks");
  const { result } = renderHook(() => useBootTasks());
  await act(async () => { await vi.advanceTimersByTimeAsync(NO_SYNC_WAIT_MS - 500); });
  expect(result.current.result).toBeNull();
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  expect(result.current.result?.stats).toEqual({ samples: 3 });
  expect(result.current.result?.offline).toBe(true);
  // Without the internet the account check gave up; the app opens anyway.
  expect(result.current.steps.find((s) => s.id === "session")?.state).toBe("failed");
  vi.useRealTimers();
});

it("waits for a running catalog update, then opens with what is new", async () => {
  vi.useFakeTimers();
  let done: (v: unknown) => void = () => {};
  const sync = new Promise((r) => { done = r; });
  const news = { packs: [{ id: "p", name: "Pack", count: 3, new: true }], newSounds: 3, firstVisit: false };
  call.mockImplementation((command: string) => {
    if (command === "get_settings") return Promise.resolve({ language: "th" });
    if (command === "library_stats") return Promise.resolve({ samples: 3 });
    if (command === "catalog_sync_progress") return Promise.resolve({ active: true, percent: 40, added: 3, known: true });
    if (command === "refresh_catalog") return sync;
    if (command === "whats_new") return Promise.resolve(news);
    return new Promise(() => {});
  });
  const { useBootTasks } = await import("./useBootTasks");
  const { result } = renderHook(() => useBootTasks());
  await act(async () => { await vi.advanceTimersByTimeAsync(20_000); });
  expect(result.current.result).toBeNull();
  expect(result.current.sync.percent).toBe(40);
  expect(result.current.canSkip).toBe(true);
  await act(async () => { done({ added: 3 }); await vi.advanceTimersByTimeAsync(50); });
  expect(result.current.result?.news).toEqual(news);
  expect(result.current.result?.offline).toBe(false);
  vi.useRealTimers();
});

it("opens at once when the user chooses to", async () => {
  vi.useFakeTimers();
  call.mockImplementation((command: string) => {
    if (command === "get_settings") return Promise.resolve({ language: "th" });
    if (command === "library_stats") return Promise.resolve({ samples: 3 });
    if (command === "catalog_sync_progress") return Promise.resolve({ active: true, percent: 10, added: 0, known: true });
    return new Promise(() => {});
  });
  const { useBootTasks } = await import("./useBootTasks");
  const { result } = renderHook(() => useBootTasks());
  await act(async () => { await vi.advanceTimersByTimeAsync(6000); });
  expect(result.current.result).toBeNull();
  act(() => result.current.skip());
  expect(result.current.result).not.toBeNull();
  vi.useRealTimers();
});
