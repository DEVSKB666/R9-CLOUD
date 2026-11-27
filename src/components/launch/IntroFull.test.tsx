import { act, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

vi.mock("../../motion/EffectsProvider", () => ({ useEffects: () => ({ level: "full" }) }));
// jsdom has no 2D canvas; the warp field just draws nothing.
HTMLCanvasElement.prototype.getContext = (() => null) as never;

afterEach(() => vi.useRealTimers());

it("full intro: logo, then each member in order with their name, then the finale, then done", async () => {
  vi.useFakeTimers();
  const { Intro, INTRO, introLength } = await import("./Intro");
  const done = vi.fn();
  render(<Intro onDone={done} />);
  expect(screen.getByAltText("R9-CLOUD")).toBeTruthy();
  const order = ["NOP REMIX", "OAT REMIX", "LOY REMIX", "FZ REMIX"];
  // The name text animates (checked in the browser); here the card in front is checked.
  await act(async () => { await vi.advanceTimersByTimeAsync(INTRO.logo + 450); });
  for (const [i, name] of order.entries()) {
    const current = document.querySelector(".intro-card.is-current img");
    expect(current?.getAttribute("alt"), `member ${i + 1} is in front`).toBe(name);
    await act(async () => { await vi.advanceTimersByTimeAsync(INTRO.member); });
  }
  expect(screen.getAllByText(/REMIX$/).length).toBe(4); // finale row captions
  expect(done).not.toHaveBeenCalled();
  await act(async () => { await vi.advanceTimersByTimeAsync(introLength(false)); });
  expect(done).toHaveBeenCalledTimes(1);
}, 20_000);
