import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { call } from "../../lib/api";
import { t } from "../../lib/i18n";
import ChordsPage from "./ChordsPage";
import { acceleratorFromEvent, shortcutLabel } from "./useFlLink";

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
  isTauri: () => true,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return { ...actual, call: vi.fn() };
});

const LINK = {
  portReady: true,
  portError: null,
  fl: null,
  seenAgo: null,
  lastRun: null,
  shortcut: "Alt+K",
  shortcutError: null,
  scriptInstalled: true,
  scriptUpToDate: true,
  menuProblem: null,
  chordChannel: "",
};
const CONNECTED = { ...LINK, fl: { api: 44, mode: "menu", channels: ["Bass", "Kick", "Serum Pad"] }, seenAgo: 1 };

function backend(overrides: Record<string, unknown> = {}) {
  const handlers: Record<string, unknown> = {
    fl_link_status: CONNECTED,
    fl_link_ping: CONNECTED,
    chords_save_link_settings: (args: { settings: { shortcut: string; chordChannel: string } }) => ({
      ...CONNECTED,
      shortcut: args.settings.shortcut,
      chordChannel: args.settings.chordChannel,
    }),
    fl_link_pause_shortcut: null,
    chords_fl_icon: null,
    fl_link_run: { ok: true, pattern: 2, pattern_name: "Bass Chords", channel: "Serum Pad", elapsed_ms: 420 },
    ...overrides,
  };
  vi.mocked(call).mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (!(command in handlers)) throw new Error(`unexpected command ${command}`);
    const handler = handlers[command];
    return (typeof handler === "function" ? (handler as (a: unknown) => unknown)(args) : handler) as never;
  });
}

const notify = vi.fn();
const saved = () =>
  vi.mocked(call).mock.calls.filter(([c]) => c === "chords_save_link_settings").map(([, a]) => (a as { settings: Record<string, unknown> }).settings);

beforeEach(() => {
  localStorage.clear();
  notify.mockReset();
  vi.mocked(call).mockReset();
  backend();
});

describe("Chords page", () => {
  it("is only FL Studio and the chord style: no MIDI files, no setup steps", async () => {
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    expect(screen.getByRole("heading", { name: t("One key in FL Studio") })).toBeTruthy();
    expect(screen.getByRole("heading", { name: t("Chord style") })).toBeTruthy();
    expect(screen.queryByText(/\.mid/)).toBeNull();
    expect(screen.queryByText(/Tools > Scripts|MIDI settings|loopMIDI/)).toBeNull();
    expect(screen.queryByRole("button", { name: /Install|Test/ })).toBeNull();
    expect([...document.querySelectorAll(".fl-keycap")].map((k) => k.textContent).join(" ")).toMatch(/K$/);
  });

  it("writes chords in FL, says where they went, and lists the press", async () => {
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    await userEvent.click(screen.getByRole("button", { name: t("Write chords in FL now") }));
    await waitFor(() => expect(call).toHaveBeenCalledWith("fl_link_run"));
    await waitFor(() => expect(notify).toHaveBeenCalledWith(expect.stringContaining("Bass Chords"), false));
    expect(notify.mock.calls.at(-1)?.[0]).toContain("Serum Pad");
    const recent = screen.getByRole("region", { name: t("Recent presses") });
    expect(within(recent).getByText("Bass Chords")).toBeTruthy();
    expect(within(recent).getByText("0.4 s")).toBeTruthy();
  });

  it("reports a failed press as an error", async () => {
    backend({ fl_link_run: { ok: false, message: "No bass notes in this piano roll." } });
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    await userEvent.click(screen.getByRole("button", { name: t("Write chords in FL now") }));
    await waitFor(() => expect(notify).toHaveBeenCalledWith("No bass notes in this piano roll.", true));
  });

  it("sends the genre, mood and feel to FL as they change", async () => {
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    await userEvent.click(within(screen.getByRole("radiogroup", { name: t("Genre") })).getByRole("radio", { name: /^Pop/ }));
    await waitFor(() => expect(saved().at(-1)?.options).toMatchObject({ style: "Pop", velocity: 0.78, humanize: 0.2 }));
    await userEvent.click(screen.getByRole("radio", { name: t("Stabs") }));
    await waitFor(() => expect(saved().at(-1)?.options).toMatchObject({ style: "Pop", rhythm: "Stabs" }));
    await userEvent.click(screen.getByRole("button", { name: t("Reset") }));
    await waitFor(() => expect(saved().at(-1)?.options).toMatchObject({ style: "Basic", rhythm: "Sam Cha" }));
  });

  it("previews the chords for an example bass, and they follow the style", async () => {
    render(<ChordsPage notify={notify} />);
    const roll = () => screen.getByRole("img", { name: new RegExp(`^${t("Chords")}:`) }).getAttribute("aria-label") ?? "";
    expect(roll()).toBe(`${t("Chords")}: Am, F, C, G`); // Basic: the key's chord on each bass note
    expect(document.querySelectorAll(".roll-chords rect").length).toBeGreaterThan(8);
    await userEvent.click(within(screen.getByRole("radiogroup", { name: t("Genre") })).getByRole("radio", { name: /^Pop/ }));
    expect(roll()).toBe(`${t("Chords")}: Am, F, C, G`);
    const before = roll();
    await userEvent.click(screen.getByRole("button", { name: t("Try another idea") }));
    expect(roll()).not.toBe(before);
    expect(document.querySelectorAll(".chords-chip.has-glyph svg").length).toBeGreaterThan(6);
  });

  it("pauses the current shortcut while recording and saves the new one", async () => {
    render(<ChordsPage notify={notify} />);
    await userEvent.click(await screen.findByRole("button", { name: t("Change the shortcut") }));
    await waitFor(() => expect(call).toHaveBeenCalledWith("fl_link_pause_shortcut", { paused: true }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "˚", code: "KeyJ", altKey: true }));
    await waitFor(() => expect(saved().at(-1)?.shortcut).toBe("Alt+J"));
  });

  it("picks the chords instrument from FL's channels", async () => {
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    await userEvent.selectOptions(screen.getByRole("combobox", { name: t("Chords instrument") }), "Serum Pad");
    await waitFor(() => expect(saved().at(-1)?.chordChannel).toBe("Serum Pad"));
  });

  it("asks to restart FL once when the previous Link script is still loaded", async () => {
    backend({ fl_link_ping: { ...CONNECTED, fl: { api: 44, functions: [] } }, fl_link_status: { ...CONNECTED, fl: { api: 44, functions: [] } } });
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Restart FL Studio once"));
    expect((screen.getByRole("button", { name: t("Write chords in FL now") }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("shortcuts", () => {
  it("turns key presses into accelerators and labels", () => {
    const press = (init: KeyboardEventInit) => acceleratorFromEvent(new KeyboardEvent("keydown", init));
    expect(press({ key: "k", code: "KeyK", metaKey: true, shiftKey: true })).toBe("CommandOrControl+Shift+K");
    expect(press({ key: "Shift", code: "ShiftLeft", shiftKey: true })).toBeNull();
    expect(press({ key: "k", code: "KeyK" })).toBeNull();
    // macOS dead keys with Option: the physical key is used, never "Dead".
    expect(press({ key: "Dead", code: "Backquote", altKey: true })).toBe("Alt+Backquote");
    expect(press({ key: "Dead", code: "KeyE", altKey: true })).toBe("Alt+E");
    expect(press({ key: "˚", code: "KeyK", altKey: true })).toBe("Alt+K");
    expect(press({ key: "Alt", code: "AltLeft", altKey: true })).toBeNull();
    expect(shortcutLabel("CommandOrControl+Shift+K")).toMatch(/K$/);
  });
});
