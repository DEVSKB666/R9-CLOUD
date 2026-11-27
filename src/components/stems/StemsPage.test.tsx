import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { call } from "../../api";
import { previewCall } from "../../preview/bridge";
import { t } from "../../i18n";
import { StemsPage } from "./StemsPage";
import { buildOptions, jobFraction } from "./useStems";

vi.mock("../../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../api")>();
  return { ...actual, call: vi.fn() };
});

/** Route commands to the UI-preview bridge, with per-test overrides. */
function backend(overrides: Record<string, unknown> = {}) {
  vi.mocked(call).mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (command in overrides) {
      const value = overrides[command];
      return typeof value === "function" ? (value as (a?: unknown) => unknown)(args) : value;
    }
    return previewCall(command, args ?? {});
  });
}

beforeEach(() => {
  HTMLCanvasElement.prototype.getContext = vi.fn(() => null) as never;
});

describe("options", () => {
  it("maps leftover choices to backend modes", () => {
    expect(buildOptions(["vocals"], "track", false).mode).toEqual({ kind: "extra_residual" });
    expect(buildOptions(["drums"], "instruments", true)).toEqual({
      stems: ["drums"],
      mode: { kind: "residual_into", stem: "instruments" },
      hq: true,
    });
    expect(buildOptions(["bass"], "drop", false).mode).toEqual({ kind: "selected_only" });
  });

  it("reports monotonic progress across stages", () => {
    const at = (stage: string, done = 0, total = 10) =>
      jobFraction({ jobId: "x", stage: stage as never, done, total });
    expect(at("decoding")).toBeLessThan(at("loading"));
    expect(at("separating", 0)).toBeLessThan(at("separating", 5));
    expect(at("separating", 10)).toBeLessThan(at("writing"));
    expect(at("done")).toBe(1);
  });
});

describe("StemsPage", () => {
  it("offers the one-time download when the engine is missing", async () => {
    const install = vi.fn(() => ({ installed: true, runtime: true, model: true, platform: "macos-aarch64", supported: true }));
    backend({
      stems_status: { installed: false, runtime: false, model: false, platform: "macos-aarch64", supported: true },
      stems_history: [],
      stems_install: install,
    });
    const notify = vi.fn();
    render(<StemsPage notify={notify} />);
    await userEvent.click(await screen.findByRole("button", { name: t("Download engine") }));
    await waitFor(() => expect(install).toHaveBeenCalled());
    expect(await screen.findByRole("button", { name: t("Split song") })).toBeTruthy();
    expect(notify).toHaveBeenCalledWith("Stem separation is ready.");
  });

  it("starts a split with the chosen stems and leftover handling", async () => {
    const start = vi.fn(() => "job-1");
    backend({ stems_history: [], stems_start: start });
    render(<StemsPage notify={vi.fn()} />);
    const split = await screen.findByRole("button", { name: t("Split song") });
    expect((split as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(screen.getByRole("button", { name: t("Choose a song") }));
    await userEvent.click(screen.getByRole("button", { name: t("Bass") }));
    await userEvent.click(screen.getByRole("radio", { name: t("Leave out") }));
    await userEvent.click(screen.getByRole("button", { name: t("Split song") }));
    await waitFor(() =>
      expect(start).toHaveBeenCalledWith({
        path: "/Users/you/Music/Midnight Drive.wav",
        options: {
          stems: ["drums", "instruments", "vocals"],
          mode: { kind: "selected_only" },
          hq: false,
        },
      }),
    );
    expect(await screen.findByRole("button", { name: t("Cancel") })).toBeTruthy();
  });

  it("opens a past split as a mixer with mute and solo per stem", async () => {
    const track = vi.fn(() => null);
    backend({ stem_player_track: track });
    render(<StemsPage notify={vi.fn()} />);
    await userEvent.click(await screen.findByRole("button", { name: /Midnight Drive/ }));
    const mute = await screen.findByRole("button", { name: `${t("Mute")} ${t("Vocals")}` });
    await userEvent.click(mute);
    expect(mute.getAttribute("aria-pressed")).toBe("true");
    expect(track).toHaveBeenCalledWith({ index: 3, gain: 1, mute: true, solo: false });
    await userEvent.click(screen.getByRole("button", { name: `${t("Solo")} ${t("Drums")}` }));
    expect(track).toHaveBeenLastCalledWith({ index: 0, gain: 1, mute: false, solo: true });
    expect(screen.getByRole("button", { name: t("Export stems") })).toBeTruthy();
  });
});
