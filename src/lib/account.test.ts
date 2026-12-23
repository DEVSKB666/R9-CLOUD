import { afterEach, expect, it, vi } from "vitest";
import { isOnThisComputer, onSignInNeeded, requireAccount, setSignedIn } from "./account";

afterEach(() => setSignedIn(null));

it("asks a guest to sign in and hands over the action to continue", () => {
  const ask = vi.fn(), retry = vi.fn();
  const off = onSignInNeeded(ask);
  expect(requireAccount(retry)).toBe(true); // not known yet
  setSignedIn(false);
  expect(requireAccount(retry)).toBe(false);
  expect(ask).toHaveBeenCalledWith(retry);
  setSignedIn(true);
  expect(requireAccount(retry)).toBe(true);
  expect(ask).toHaveBeenCalledTimes(1);
  off();
});

it("treats downloaded and imported sounds as already here", () => {
  expect(isOnThisComputer({ source: "cloud", localAvailable: false })).toBe(false);
  expect(isOnThisComputer({ source: "cloud", localAvailable: true })).toBe(true);
  expect(isOnThisComputer({ source: "local" })).toBe(true);
  expect(isOnThisComputer({})).toBe(false);
});
