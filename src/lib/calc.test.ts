import { describe, expect, it } from "vitest";
import { CalcError, convertUnits, evaluate, formatNumber } from "./calc";

describe("evaluate", () => {
  it("follows the order of operations", () => {
    expect(evaluate("1 + 2 * 3")).toBe(7);
    expect(evaluate("(1 + 2) * 3")).toBe(9);
    expect(evaluate("2^3^2")).toBe(512);
    expect(evaluate("-2^2")).toBe(-4);
    expect(evaluate("2^-1")).toBe(0.5);
    expect(evaluate("10 - 4 - 3")).toBe(3);
    expect(evaluate("100 / 10 / 2")).toBe(5);
    expect(evaluate("2 * -3")).toBe(-6);
  });

  it("reads the signs people type", () => {
    expect(evaluate("12 × 3 ÷ 4")).toBe(9);
    expect(evaluate("10 − 3")).toBe(7);
    expect(evaluate("2 ** 10")).toBe(1024);
    expect(evaluate("1,234,567 + 1")).toBe(1234568);
    expect(evaluate("60000 / 128 =")).toBe(468.75);
    expect(evaluate("√(16) + 2π")).toBeCloseTo(4 + 2 * Math.PI, 9);
  });

  it("tells a percentage from a remainder", () => {
    expect(evaluate("15% * 200")).toBe(30);
    expect(evaluate("15% of 200")).toBe(30);
    expect(evaluate("200 * 7%")).toBe(14);
    expect(evaluate("10 % 3")).toBe(1);
    expect(evaluate("(50 + 50)%")).toBe(1);
    expect(evaluate("50% + 1")).toBe(1.5);
    expect(evaluate("50% - 1")).toBe(-0.5);
  });

  it("knows functions, constants and factorials", () => {
    expect(evaluate("sqrt(2)^2")).toBe(2);
    expect(evaluate("max(1, 7, 3) + min(4, 2)")).toBe(9);
    expect(evaluate("log(1000)")).toBe(3);
    expect(evaluate("log2(8) + ln(e)")).toBe(4);
    expect(evaluate("5!")).toBe(120);
    expect(evaluate("round(2.5) + floor(-1.2)")).toBe(1);
    expect(evaluate("12 * log2(140/128)")).toBeCloseTo(1.5514, 3);
  });

  it("has no noise of binary fractions", () => {
    expect(evaluate("0.1 + 0.2")).toBe(0.3);
    expect(evaluate("1.1 * 3")).toBe(3.3);
  });

  it("refuses what is not arithmetic, and never runs it as code", () => {
    for (const bad of ["", "1 +", "2 / 0", "(1 + 2", "1 + 2)", "alert(1)", "constructor(1)", "a", "1 ; 2", "sqrt 4", "sqrt(-1)", "171!", "toString()", "__proto__"]) expect(() => evaluate(bad), bad).toThrow(CalcError);
  });
});

describe("formatNumber", () => {
  it("groups thousands and keeps the decimals that count", () => {
    expect(formatNumber(1234567.891)).toBe("1,234,567.891");
    expect(formatNumber(0.1)).toBe("0.1");
    expect(formatNumber(1.5e21)).toBe("1.5e+21");
    expect(formatNumber(0)).toBe("0");
  });
});

describe("convertUnits", () => {
  it("converts within one kind of quantity", () => {
    expect(convertUnits(1, "mile", "km")).toBe(1.609344);
    expect(convertUnits(6, "ft", "cm")).toBe(182.88);
    expect(convertUnits(70, "kg", "lb")).toBeCloseTo(154.324, 2);
    expect(convertUnits(100, "km/h", "mph")).toBeCloseTo(62.137, 2);
    expect(convertUnits(1, "GiB", "MB")).toBeCloseTo(1073.741824, 6);
    expect(convertUnits(3, "minutes", "s")).toBe(180);
    expect(convertUnits(180, "deg", "rad")).toBeCloseTo(Math.PI, 9);
  });

  it("knows Thai names and Thai land units", () => {
    expect(convertUnits(1, "ไร่", "ตารางเมตร")).toBe(1600);
    expect(convertUnits(2, "งาน", "ตารางวา")).toBe(200);
    expect(convertUnits(1, "ไร่", "งาน")).toBe(4);
    expect(convertUnits(5, "กิโลเมตร", "เมตร")).toBe(5000);
    expect(convertUnits(1, "เส้น", "วา")).toBe(20);
  });

  it("converts temperatures with their offsets", () => {
    expect(convertUnits(100, "C", "F")).toBe(212);
    expect(convertUnits(32, "°F", "°C")).toBe(0);
    expect(convertUnits(0, "เซลเซียส", "K")).toBe(273.15);
    expect(convertUnits(-300, "C", "K")).toBeNull();
  });

  it("does not mix kinds or invent units", () => {
    expect(convertUnits(1, "kg", "m")).toBeNull();
    expect(convertUnits(1, "C", "m")).toBeNull();
    expect(convertUnits(1, "banana", "m")).toBeNull();
    expect(convertUnits(1, "constructor", "m")).toBeNull();
    expect(convertUnits(1, "toString", "c")).toBeNull();
  });
});
