import { render, screen, waitFor } from "@testing-library/react";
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
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return { ...actual, call: vi.fn() };
});

const DAWS = [
  { id: "fl-studio", name: "FL Studio", installed: true, path: "/Applications/FL Studio 2026.app", icon: null, opensMidi: true },
  { id: "ableton-live", name: "Ableton Live", installed: true, path: "/Applications/Ableton Live 12 Suite.app", icon: null, opensMidi: false },
  { id: "logic-pro", name: "Logic Pro", installed: false, path: null, icon: null, opensMidi: true },
];
const LINK = {
  portReady: true,
  portError: null,
  fl: null,
  seenAgo: null,
  lastRun: null,
  shortcut: "CommandOrControl+Shift+K",
  shortcutError: null,
  scriptInstalled: true,
  scriptUpToDate: true,
  menuProblem: null,
  chordChannel: "",
  newPattern: true,
};
const CONNECTED = { ...LINK, fl: { api: 44, mode: "menu", channels: ["Bass", "Kick", "Serum Pad"] }, seenAgo: 1 };
const NOT_INSTALLED = { flFound: true, installed: false, upToDate: false, path: "/Docs/R9 Bass to Chords.pyscript" };

function backend(overrides: Record<string, unknown> = {}) {
  const handlers: Record<string, unknown> = {
    chords_daws: DAWS,
    chords_fl_script: NOT_INSTALLED,
    chords_write_midi: "/data/Chords/R9 Chords.mid",
    chords_install_fl_script: { ...NOT_INSTALLED, installed: true, upToDate: true },
    chords_open_in_daw: null,
    fl_link_status: LINK,
    fl_link_ping: CONNECTED,
    chords_save_link_settings: (args: { settings: { shortcut: string; chordChannel: string; newPattern: boolean } }) => ({
      ...CONNECTED,
      shortcut: args.settings.shortcut,
      chordChannel: args.settings.chordChannel,
      newPattern: args.settings.newPattern,
    }),
    fl_link_pause_shortcut: null,
    fl_link_run: { ok: true, pattern: 2, pattern_name: "Bass Chords", channel: "Serum Pad", chords: ["Am", "F", "C", "G"] },
    fl_link_install: LINK,
    ...overrides,
  };
  vi.mocked(call).mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    if (!(command in handlers)) throw new Error(`unexpected command ${command}`);
    const handler = handlers[command];
    return (typeof handler === "function" ? (handler as (a: unknown) => unknown)(args) : handler) as never;
  });
}

const notify = vi.fn();
const rollLabel = () => screen.getByRole("img", { name: new RegExp(`^${t("Chords")}:`) }).getAttribute("aria-label") ?? "";

beforeEach(() => {
  localStorage.clear();
  notify.mockReset();
  backend();
});

describe("Chords from bass page", () => {
  it("walks through four steps and shows the chords for the example bass", async () => {
    render(<ChordsPage notify={notify} />);
    for (const title of ["Your bass", "Style", "Listen and pick", "Send to your DAW"]) {
      expect(screen.getByRole("heading", { name: t(title) })).toBeTruthy();
    }
    expect(rollLabel()).toContain("Amadd9");
    await screen.findByText("FL Studio");
  });

  it("changes the chords when another style is picked", async () => {
    render(<ChordsPage notify={notify} />);
    await userEvent.click(screen.getByRole("radio", { name: /^Pop/ }));
    expect(rollLabel()).toBe(`${t("Chords")}: Am, F, C, G`);
  });

  it("offers another idea for the same bass", async () => {
    render(<ChordsPage notify={notify} />);
    const before = rollLabel();
    await userEvent.click(screen.getByRole("button", { name: t("Try another idea") }));
    expect(screen.getByText(`${t("Idea")} 2`)).toBeTruthy();
    expect(rollLabel()).not.toBe(before);
  });

  it("installs the FL Studio script from the FL Studio card and shows the shortcut", async () => {
    render(<ChordsPage notify={notify} />);
    await userEvent.click(await screen.findByRole("button", { name: t("Add to FL Studio") }));
    expect(call).toHaveBeenCalledWith("chords_install_fl_script");
    await screen.findByText(t("Installed for you"));
    expect(document.querySelector(".daw-card-hint kbd")?.textContent).toMatch(/Y$/);
  });

  it("opens a DAW that cannot take MIDI files without a file, and says to drag", async () => {
    render(<ChordsPage notify={notify} />);
    await waitFor(() => expect(call).toHaveBeenCalledWith("chords_write_midi", expect.anything()));
    const open = await screen.findByRole("button", { name: new RegExp(`${t("Open")} Ableton Live`) });
    await userEvent.click(open);
    expect(call).toHaveBeenCalledWith("chords_open_in_daw", { id: "ableton-live", path: null });
    expect(notify.mock.calls.at(-1)?.[0]).toContain("Ableton Live");
  });

  it("connects to FL Studio by itself and writes chords into the next pattern", async () => {
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    expect(screen.getByText(t("In FL Studio, play your bass in its piano roll and press"), { exact: false })).toBeTruthy();
    expect(screen.queryByText(/Tools > Scripts/)).toBeNull(); // nothing to set up in FL
    await userEvent.click(screen.getByRole("button", { name: t("Write chords in FL now") }));
    await waitFor(() => expect(call).toHaveBeenCalledWith("fl_link_run"));
    await waitFor(() => expect(notify.mock.calls.at(-1)?.[0]).toContain("Bass Chords"));
  });

  it("pauses the current shortcut while recording and saves the new one", async () => {
    render(<ChordsPage notify={notify} />);
    await userEvent.click(await screen.findByRole("button", { name: t("Change the shortcut") }));
    await waitFor(() => expect(call).toHaveBeenCalledWith("fl_link_pause_shortcut", { paused: true }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "˚", code: "KeyK", altKey: true }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith("chords_save_link_settings", expect.objectContaining({ settings: expect.objectContaining({ shortcut: "Alt+K" }) })),
    );
  });

  it("switches between a new pattern every press and overwriting", async () => {
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    await userEvent.click(screen.getByRole("switch", { name: t("New pattern every press") }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith("chords_save_link_settings", expect.objectContaining({ settings: expect.objectContaining({ newPattern: false }) })),
    );
  });

  it("picks the chords instrument from FL's channels", async () => {
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("Connected to FL Studio"));
    await userEvent.selectOptions(screen.getByRole("combobox", { name: new RegExp(t("Chords instrument")) }), "Serum Pad");
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith("chords_save_link_settings", expect.objectContaining({ settings: expect.objectContaining({ chordChannel: "Serum Pad" }) })),
    );
  });

  it("asks to restart FL when the previous Link script is still loaded", async () => {
    backend({ fl_link_ping: { ...CONNECTED, fl: { api: 44, ilmcp: false, functions: [] } } });
    render(<ChordsPage notify={notify} />);
    await screen.findByText(t("FL Studio still runs the previous Link script. Restart FL Studio once to load the new one."), { exact: false });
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
