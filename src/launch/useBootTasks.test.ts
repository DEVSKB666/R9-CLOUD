import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", async (orig) => ({ ...(await orig<typeof import("@tauri-apps/api/core")>()), isTauri: () => true }));
const call = vi.fn();
vi.mock("../lib/api", async (orig) => ({
  ...(await orig<typeof import("../lib/api")>()),
  call: (...args: unknown[]) => call(...args),
  remote: () => Promise.resolve({}),
}));

it("opens the app once local work is done, without waiting for the internet", async () => {
  vi.useFakeTimers();
  const never = new Promise(() => {});
  call.mockImplementation((command: string) => {
    if (command === "get_settings") return Promise.resolve({ language: "th" });
    if (command === "library_stats") return Promise.resolve({ samples: 3 });
    return never; // get_session and refresh_catalog: no network
  });
  const { useBootTasks } = await import("./useBootTasks");
  const { result } = renderHook(() => useBootTasks());
  await act(async () => { await vi.advanceTimersByTimeAsync(50); });
  expect(result.current.result).not.toBeNull();
  expect(result.current.result?.stats).toEqual({ samples: 3 });
  // The account check keeps running in the background.
  expect(result.current.steps.find((s) => s.id === "session")?.state).toBe("running");
  vi.useRealTimers();
});
