import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Boot } from "./Boot";

afterEach(() => { localStorage.clear(); vi.useRealTimers(); });

it("shows the launch screen, then first-run setup, then the app", async () => {
  vi.useFakeTimers();
  render(<Boot><p>library ready</p></Boot>);
  expect(screen.getByRole("status", { name: /R9-CLOUD/ })).toBeTruthy();
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  expect(screen.getByRole("dialog", { name: /R9-CLOUD/ })).toBeTruthy();
  fireEvent.click(screen.getByText(/Skip setup|ข้ามการตั้งค่า/));
  expect(screen.getByText("library ready")).toBeTruthy();
  expect(localStorage.getItem("r9.onboarded.v1")).toBe("1");
});

it("returning users go straight from the launch screen to the app", async () => {
  vi.useFakeTimers();
  localStorage.setItem("r9.onboarded.v1", "1");
  render(<Boot><p>library ready</p></Boot>);
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("library ready")).toBeTruthy();
});

it("walks through the three setup steps", async () => {
  vi.useFakeTimers();
  render(<Boot><p>library ready</p></Boot>);
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  const next = () => fireEvent.click(screen.getByRole("button", { name: /^(Next|ถัดไป)$/ }));
  next();
  expect(screen.getByRole("slider", { name: /cache|แคช/i })).toBeTruthy();
  next();
  fireEvent.click(screen.getByRole("button", { name: /^(Start listening|เริ่มฟังเลย)$/ }));
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(screen.getByText("library ready")).toBeTruthy();
});
