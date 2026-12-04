import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { connectionAlerts } from "./connectionAlerts";

describe("live catalog link alerts", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());
  const setup = () => {
    const said: string[] = [];
    const alerts = connectionAlerts({
      lost: (s) => said.push(`lost:${s}`),
      restored: () => said.push("restored"),
      status: (s) => said.push(`status:${s}`),
    });
    return { said, alerts };
  };

  it("says nothing when the link comes back quickly", () => {
    const { said, alerts } = setup();
    alerts.update("online");
    alerts.update("offline");
    vi.advanceTimersByTime(5_000);
    alerts.update("online");
    vi.advanceTimersByTime(60_000);
    expect(said).toEqual(["status:online", "status:online"]);
  });

  it("says lost after 30 s, once, and restored when back", () => {
    const { said, alerts } = setup();
    alerts.update("offline");
    vi.advanceTimersByTime(29_000);
    expect(said).toEqual([]);
    vi.advanceTimersByTime(1_000);
    alerts.update("offline");
    vi.advanceTimersByTime(60_000);
    alerts.update("online");
    expect(said).toEqual(["lost:offline", "status:offline", "restored", "status:online"]);
  });
});
