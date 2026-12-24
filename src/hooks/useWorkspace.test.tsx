import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

const call = vi.fn();
vi.mock("../lib/api", async (original) => ({ ...(await original<typeof import("../lib/api")>()), call: (...a: unknown[]) => call(...a) }));
vi.mock("./useDesktopStatus", () => {
  const status = { announcements: [], markAnnouncementsRead: () => {} };
  return { useDesktopStatus: () => status };
});
import { useWorkspace } from "./useWorkspace";

type Asked = { offset: number; limit: number; instrument?: string };
const asked = () => call.mock.calls.filter(([c]) => c === "library_search").map(([, a]) => (a as { query: Asked }).query);
let failing = false;
let slow: Record<string, Promise<void>> = {};
/** Like the library: `total` rows, one page per request. */
const totals: Record<string, number> = { "": 1000, Drums: 340, Bass: 30 };

beforeEach(() => {
  failing = false;
  slow = {};
  call.mockReset();
  call.mockImplementation(async (command: string, args?: { query: Asked }) => {
    if (command === "library_search") {
      const { offset, limit, instrument = "" } = args!.query;
      await slow[instrument];
      if (failing) throw new Error("busy");
      const total = totals[instrument];
      const n = Math.max(0, Math.min(limit, 500, total - offset));
      return { total, samples: Array.from({ length: n }, (_, i) => ({ id: `${instrument}${offset + i}`, pack: "P", name: "x" })) };
    }
    if (command === "list_packs" || command === "notifications") return [];
    if (command === "library_stats") return { samples: 1000 };
    if (command === "get_session") return { authenticated: false, isOwner: false, role: "guest", credits: 0 };
    return {};
  });
});

it("reads a list of 1,000 sounds to the end, one page at a time", async () => {
  const { result } = renderHook(() => useWorkspace());
  await waitFor(() => expect(result.current.samples).toHaveLength(100));
  for (let i = 2; i <= 10; i++) {
    await act(() => result.current.loadMore());
    expect(result.current.samples).toHaveLength(i * 100);
  }
  expect(new Set(result.current.samples.map((s) => s.id)).size).toBe(1000);
  expect(result.current.total).toBe(1000);
  expect(asked().every((q) => q.limit <= 500)).toBe(true);
  // The library changed: the open part is read again, not cut back to the start.
  await act(() => result.current.refresh());
  expect(result.current.samples).toHaveLength(1000);
});

it("a filter change starts a new list and ignores answers for the old one", async () => {
  const { result } = renderHook(() => useWorkspace());
  await waitFor(() => expect(result.current.samples).toHaveLength(100));
  await act(() => result.current.loadMore());
  let release = () => {};
  slow.Drums = new Promise((done) => (release = done));
  act(() => result.current.setQuery((q) => ({ ...q, instrument: "Drums", offset: 0 })));
  await waitFor(() => expect(asked().at(-1)!.instrument).toBe("Drums"));
  expect(result.current.loading).toBe(true);
  act(() => result.current.setQuery((q) => ({ ...q, instrument: "Bass", offset: 0 })));
  await waitFor(() => expect(result.current.total).toBe(30));
  await act(async () => release());
  expect(result.current.samples.map((s) => s.id)).toContain("Bass0");
  expect(result.current.total).toBe(30);
  expect(result.current.loading).toBe(false);
  // One request per choice.
  expect(asked().filter((q) => q.instrument === "Bass")).toHaveLength(1);
  expect(asked().at(-1)).toMatchObject({ offset: 0, limit: 100 });
});

it("a page that fails keeps the list and can be tried again", async () => {
  const { result } = renderHook(() => useWorkspace());
  await waitFor(() => expect(result.current.samples).toHaveLength(100));
  failing = true;
  await act(() => result.current.loadMore());
  expect(result.current.moreFailed).toBe(true);
  expect(result.current.loadingMore).toBe(false);
  expect(result.current.samples).toHaveLength(100);
  expect(result.current.error).toBe("");
  failing = false;
  await act(() => result.current.loadMore());
  expect(result.current.samples).toHaveLength(200);
  expect(result.current.moreFailed).toBe(false);
});
