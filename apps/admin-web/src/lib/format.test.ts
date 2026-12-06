import { describe, expect, it } from "vitest";
import { change, formatBytes, formatDuration, formatNumber, formatRelative } from "./format";
import { safeNext } from "./safe-next";

describe("format", () => {
  it("formats bytes with binary units", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(5 * 1024 ** 3)).toBe("5.0 GB");
    expect(formatBytes(null)).toBe("–");
  });
  it("never invents a number for missing data", () => {
    expect(formatNumber(undefined)).toBe("–");
    expect(change(5, 0)).toBeNull();
    expect(change(0, 0)).toBe(0);
    expect(change(15, 10)).toBeCloseTo(0.5);
  });
  it("formats durations and relative times", () => {
    expect(formatDuration(250)).toBe("250 ms");
    expect(formatDuration(90_000)).toBe("1 นาที");
    expect(formatRelative(1_000_000, 1_010_000)).toBe("เมื่อสักครู่");
  });
});

describe("safeNext", () => {
  it("keeps same-site paths only", () => {
    expect(safeNext("/jobs?state=failed")).toBe("/jobs?state=failed");
    expect(safeNext("//evil.example")).toBe("/");
    expect(safeNext("https://evil.example")).toBe("/");
    expect(safeNext("/\\evil.example")).toBe("/");
    expect(safeNext("/api/core/v1/admin/me")).toBe("/");
    expect(safeNext(null)).toBe("/");
  });
});
