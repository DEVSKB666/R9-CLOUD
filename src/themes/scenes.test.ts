import { expect, it } from "vitest";
import { festivalOn, novemberFullMoon, setScene } from "./scenes";

const on = (day: string) => festivalOn(new Date(`${day}T12:00:00`));

it("finds the festival of a day", () => {
  expect(on("2026-12-26")).toBe("christmas");
  expect(on("2026-12-31")).toBe("newyear");
  expect(on("2027-01-02")).toBe("newyear");
  expect(on("2027-02-14")).toBe("valentine");
  expect(on("2027-04-13")).toBe("songkran");
  expect(on("2027-10-31")).toBe("halloween");
  expect(on("2027-07-01")).toBeNull();
});

it("follows the moon", () => {
  // Loy Krathong was on 15 November 2024 and 5 November 2025.
  for (const day of ["2024-11-15", "2025-11-05"])
    expect(Math.abs(novemberFullMoon(Number(day.slice(0, 4))) - Date.parse(`${day}T12:00:00Z`))).toBeLessThan(1.5 * 86_400_000);
  expect(on("2024-11-15")).toBe("loykrathong");
  // New Year's Day of the Chinese calendar in 2025 and 2026.
  expect(on("2025-01-29")).toBe("chinese");
  expect(on("2026-02-17")).toBe("chinese");
});

it("keeps the choice and marks the page", () => {
  setScene({ choice: "halloween" });
  expect(document.documentElement.dataset.scene).toBe("halloween");
  expect(localStorage.getItem("r9.scene")).toBe("halloween");
  setScene({ choice: "auto" });
  expect(document.documentElement.dataset.scene).toBe(festivalOn(new Date()) ?? "sunset");
});
