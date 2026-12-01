import { afterEach, expect, it } from "vitest";
import { clearRemoteCache, invalidateFor, readCached, revalidate, setCacheScope, subscribe } from "./remoteCache";

afterEach(() => { clearRemoteCache(); setCacheScope("anon"); });

it("serves the last copy, refreshes it, and shares identical requests in flight", async () => {
  setCacheScope("user-a");
  let calls = 0;
  const fetcher = () => new Promise<{ n: number }>((r) => setTimeout(() => r({ n: ++calls }), 5));
  const [a, b] = await Promise.all([revalidate("/v1/artists", fetcher), revalidate("/v1/artists", fetcher)]);
  expect(calls).toBe(1);
  expect(a).toEqual(b);
  expect(readCached("/v1/artists")?.data).toEqual({ n: 1 });
  const seen: unknown[] = [];
  const off = subscribe("/v1/artists", (d) => seen.push(d));
  await revalidate("/v1/artists", fetcher);
  off();
  expect(seen).toEqual([{ n: 2 }]);
});

it("keeps accounts apart and survives a restart through storage", async () => {
  setCacheScope("user-a");
  await revalidate("/v1/admin/sources", async () => ({ owner: "a" }));
  setCacheScope("user-b");
  expect(readCached("/v1/admin/sources")).toBeNull();
  setCacheScope("user-a");
  expect(readCached("/v1/admin/sources")?.data).toEqual({ owner: "a" }); // from localStorage
  clearRemoteCache();
  expect(readCached("/v1/admin/sources")).toBeNull();
});

it("writes invalidate the same resource only", async () => {
  setCacheScope("u");
  await revalidate("/v1/artists", async () => ({ list: 1 }));
  await revalidate("/v1/artists/illenium", async () => ({ one: 1 }));
  await revalidate("/v1/admin/pack-management", async () => ({ packs: 1 }));
  invalidateFor("/v1/admin/artists/illenium");
  expect(readCached("/v1/artists")).toBeNull();
  expect(readCached("/v1/artists/illenium")).toBeNull();
  expect(readCached("/v1/admin/pack-management")?.data).toEqual({ packs: 1 });
});

it("a hung request is not shared forever", async () => {
  setCacheScope("u");
  const realNow = Date.now;
  let now = 1_000_000;
  Date.now = () => now;
  try {
    const hung = revalidate("/v1/admin/sources", () => new Promise<never>(() => {}));
    void hung;
    now += 9000;
    const fresh = await revalidate("/v1/admin/sources", async () => ({ ok: true }));
    expect(fresh).toEqual({ ok: true });
  } finally {
    Date.now = realNow;
  }
});
