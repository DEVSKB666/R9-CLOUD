import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Boot, shouldPlayIntro } from "./Boot";
import { INTRO, introLength } from "./Intro";

afterEach(() => { localStorage.clear(); vi.useRealTimers(); });

/** The intro is loaded on demand. */
async function introLoaded() {
  for (let i = 0; i < 10 && !screen.queryByRole("dialog", { name: /R9CLUB/ }); i++)
    await act(async () => { await vi.advanceTimersByTimeAsync(10); });
}

it("plays the intro on first launch and after an update, not on every launch", () => {
  expect(shouldPlayIntro()).toBe(true);
  localStorage.setItem("r9.introSeenVersion", __APP_VERSION__);
  expect(shouldPlayIntro()).toBe(false);
  localStorage.setItem("r9.introSeenVersion", "0.0.1");
  expect(shouldPlayIntro()).toBe(true);
  localStorage.setItem("r9.introSeenVersion", __APP_VERSION__);
  localStorage.setItem("r9.intro.always", "1");
  expect(shouldPlayIntro()).toBe(true);
});

it("plays the intro on launch, then first-run setup, then the app", async () => {
  vi.useFakeTimers();
  render(<Boot intro><p>library ready</p></Boot>);
  await introLoaded();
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
  await introLoaded();
  fireEvent.click(screen.getByRole("button", { name: /Skip|ข้าม/ }));
  expect(screen.getByText("library ready")).toBeTruthy();
  unmount();
  render(<Boot intro><p>library ready</p></Boot>);
  await introLoaded();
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
