import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Boot } from "./Boot";
import { INTRO, introLength } from "./Intro";

afterEach(() => { localStorage.clear(); vi.useRealTimers(); });

it("plays the intro on launch, then first-run setup, then the app", async () => {
  vi.useFakeTimers();
  render(<Boot intro><p>library ready</p></Boot>);
  expect(screen.getByRole("dialog", { name: /R9CLUB/ })).toBeTruthy();
  expect(screen.getByAltText("R9-CLOUD")).toBeTruthy();
  // Effects are off in tests → the calm intro: logo, then all four members.
  await act(async () => { await vi.advanceTimersByTimeAsync(INTRO.calmLogo + 50); });
  for (const name of ["NOP REMIX", "OAT REMIX", "LOY REMIX", "FZ REMIX"]) expect(screen.getByAltText(name)).toBeTruthy();
  await act(async () => { await vi.advanceTimersByTimeAsync(introLength(true)); });
  expect(screen.getByRole("dialog", { name: /R9-CLOUD/ })).toBeTruthy(); // setup
  fireEvent.click(screen.getByText(/Skip setup|ข้ามการตั้งค่า/));
  expect(screen.getByText("library ready")).toBeTruthy();
  expect(localStorage.getItem("r9.onboarded.v1")).toBe("1");
});

it("the intro can be skipped with a click or Esc", async () => {
  vi.useFakeTimers();
  localStorage.setItem("r9.onboarded.v1", "1");
  const { unmount } = render(<Boot intro><p>library ready</p></Boot>);
  fireEvent.click(screen.getByRole("button", { name: /Skip|ข้าม/ }));
  expect(screen.getByText("library ready")).toBeTruthy();
  unmount();
  render(<Boot intro><p>library ready</p></Boot>);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.getByText("library ready")).toBeTruthy();
});

it("returning users go straight to the app when the intro is off", async () => {
  vi.useFakeTimers();
  localStorage.setItem("r9.onboarded.v1", "1");
  render(<Boot intro={false}><p>library ready</p></Boot>);
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("library ready")).toBeTruthy();
});

it("walks through the three setup steps", async () => {
  vi.useFakeTimers();
  render(<Boot intro={false}><p>library ready</p></Boot>);
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  const next = () => fireEvent.click(screen.getByRole("button", { name: /^(Next|ถัดไป)$/ }));
  next();
  expect(screen.getByRole("slider", { name: /cache|แคช/i })).toBeTruthy();
  next();
  fireEvent.click(screen.getByRole("button", { name: /^(Start listening|เริ่มฟังเลย)$/ }));
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(screen.getByText("library ready")).toBeTruthy();
});
