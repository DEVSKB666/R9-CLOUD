import { beforeEach, describe, expect, it } from "vitest";
import { areaKeys, keys, staleKeys } from "./handlers";
import { liveSnapshot, pushLive, resetLive, toLivePoint } from "./live";

describe("live metrics", () => {
  beforeEach(() => resetLive());

  it("turns a metrics event into percentages and unknown stays null", () => {
    const point = toLivePoint(
      {
        host: { cpuPercent: 12.5, memory: { usedBytes: 2, totalBytes: 8 }, network: { rxBytesPerSec: 100, txBytesPerSec: null } } as never,
        api: { requestsPerMinute: 30, p95Ms: 40, errorRate: 0 } as never,
      },
      1000,
    );
    expect(point).toEqual({ at: 1000, cpu: 12.5, memory: 25, rx: 100, tx: null, rpm: 30, p95: 40, errorRate: 0 });
    expect(toLivePoint({ host: null, api: undefined as never }).cpu).toBeNull();
  });

  it("keeps a bounded window", () => {
    for (let i = 0; i < 350; i++) pushLive({ at: i, cpu: i, memory: null, rx: null, tx: null, rpm: null, p95: null, errorRate: null });
    const window = liveSnapshot();
    expect(window).toHaveLength(300);
    expect(window[0]?.at).toBe(50);
    expect(window.at(-1)?.at).toBe(349);
  });
});

describe("data.changed", () => {
  it("refreshes only the views of the areas that moved", () => {
    expect(areaKeys(["users"])).toEqual([keys.accounts, keys.overview, keys.analytics]);
    expect(areaKeys(["catalog", "packs"]).length).toBe(4);
    expect(staleKeys({ type: "data.changed", resourceType: "", payload: { areas: ["usage"] } })).toEqual([keys.analytics, keys.overview]);
    expect(areaKeys(["unknown"])).toEqual([]);
  });
});
