import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { clearToasts, getToasts, toast } from "../../lib/toast";
import { Toaster } from "./Toaster";

describe("Toaster", () => {
  afterEach(() => {
    act(() => clearToasts());
    vi.useRealTimers();
  });

  it("stacks notifications and marks errors as alerts", () => {
    render(<Toaster />);
    act(() => {
      toast("Chords written to Bass Chords");
      toast("FL Studio did not answer", "error");
    });
    expect(screen.getByRole("status").textContent).toContain("Chords written to Bass Chords");
    expect(screen.getByRole("alert").textContent).toContain("FL Studio did not answer");
  });

  it("shows the same message once", () => {
    render(<Toaster />);
    act(() => {
      toast("Saved");
      toast("Saved");
    });
    expect(screen.getAllByRole("status")).toHaveLength(1);
  });

  it("leaves on its own, and can be closed", async () => {
    vi.useFakeTimers();
    render(<Toaster />);
    act(() => {
      toast("Short", "success", { duration: 1000 });
      toast("Stays", "info", { duration: 0 });
    });
    await act(async () => {
      vi.advanceTimersByTime(1500);
    });
    expect(getToasts().map((t) => t.message)).toEqual(["Stays"]); // the exit animation still runs
    fireEvent.click(screen.getAllByRole("button").at(-1)!);
    expect(getToasts()).toEqual([]);
  });
});

describe("a pack that just arrived", () => {
  afterEach(() => act(() => clearToasts()));

  it("shows its name and count, and opens it", async () => {
    const { packToast } = await import("../../lib/toast");
    const open = vi.fn();
    render(<Toaster />);
    act(() => {
      packToast({ name: "DVRKCLOUD Melodic Bass Vol.2", count: 204, newPack: true, open });
    });
    const card = screen.getByRole("status");
    expect(card.textContent).toContain("DVRKCLOUD Melodic Bass Vol.2");
    expect(card.textContent).toContain("204");
    expect(card.className).toContain("is-new");
    fireEvent.click(screen.getByText("DVRKCLOUD Melodic Bass Vol.2"));
    expect(open).toHaveBeenCalledOnce();
    expect(getToasts()).toHaveLength(0);
  });

  it("the same pack again updates its card", async () => {
    const { packToast } = await import("../../lib/toast");
    render(<Toaster />);
    act(() => {
      packToast({ name: "HIT KIT V3", count: 10, newPack: false, open: () => {} });
      packToast({ name: "HIT KIT V3", count: 25, newPack: false, open: () => {} });
    });
    expect(getToasts()).toHaveLength(1);
    expect(screen.getByRole("status").textContent).toContain("25");
  });
});
