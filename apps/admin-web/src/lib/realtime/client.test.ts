import { describe, expect, it } from "vitest";
import { backoff, Dedupe } from "./client";
import { keys, staleKeys } from "./handlers";

describe("backoff", () => {
  it("grows exponentially, keeps jitter in the upper half and caps at 30 s", () => {
    expect(backoff(0, () => 0)).toBe(500);
    expect(backoff(0, () => 1)).toBe(1000);
    expect(backoff(3, () => 0)).toBe(4000);
    expect(backoff(20, () => 1)).toBe(30_000);
  });
});

describe("Dedupe", () => {
  it("applies each id once and forgets the oldest past capacity", () => {
    const d = new Dedupe(2);
    expect(d.fresh(1)).toBe(true);
    expect(d.fresh(1)).toBe(false);
    expect(d.fresh(2)).toBe(true);
    expect(d.fresh(3)).toBe(true);
    expect(d.fresh(1)).toBe(true);
    expect(d.fresh(null)).toBe(true);
    expect(d.fresh(null)).toBe(true);
  });
});

describe("staleKeys", () => {
  it("maps events to the views they change", () => {
    expect(staleKeys({ type: "job.failed", resourceType: "job_kind" })).toContainEqual(keys.jobs);
    expect(staleKeys({ type: "staff.updated", resourceType: "staff" })).toContainEqual(keys.me);
    expect(staleKeys({ type: "unknown.thing", resourceType: "" })).toEqual([]);
  });
});
