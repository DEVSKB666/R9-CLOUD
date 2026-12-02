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
};
const CONNECTED = { ...LINK, fl: { api: 40, ilmcp: true, runPRScript: true, functions: ["runPRScript"] }, seenAgo: 1 };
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
    chords_save_link_settings: (args: { settings: { shortcut: string } }) => ({ ...LINK, shortcut: args.settings.shortcut }),
    fl_link_run: { ok: true, pattern: 2, pattern_name: "Bass Chords", chords: ["Am", "F", "C", "G"] },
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
    expect(screen.getByText(t("Ready. In FL Studio, open your bass pattern and press"), { exact: false })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: t("Write chords in FL now") }));
    await waitFor(() => expect(call).toHaveBeenCalledWith("fl_link_run"));
    await waitFor(() => expect(notify.mock.calls.at(-1)?.[0]).toContain("Bass Chords"));
  });

  it("records a new shortcut", async () => {
    render(<ChordsPage notify={notify} />);
    const recorder = await screen.findByRole("button", { name: t("Change the shortcut") });
    await userEvent.click(recorder);
    await userEvent.keyboard("{Control>}{Alt>}j{/Alt}{/Control}");
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith("chords_save_link_settings", expect.objectContaining({ settings: expect.objectContaining({ shortcut: "CommandOrControl+Alt+J" }) })),
    );
  });

  it("says plainly when this FL version cannot run the link", async () => {
    backend({ fl_link_ping: { ...CONNECTED, fl: { api: 30, ilmcp: false, functions: [] } } });
    render(<ChordsPage notify={notify} />);
    await screen.findByText(/R9 Bass to Chords/, { selector: ".link-warn" });
    expect((screen.getByRole("button", { name: t("Write chords in FL now") }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("shortcuts", () => {
  it("turns key presses into accelerators and labels", () => {
    const press = (init: KeyboardEventInit) => acceleratorFromEvent(new KeyboardEvent("keydown", init));
    expect(press({ key: "k", code: "KeyK", metaKey: true, shiftKey: true })).toBe("CommandOrControl+Shift+K");
    expect(press({ key: "Shift", code: "ShiftLeft", shiftKey: true })).toBeNull();
    expect(press({ key: "k", code: "KeyK" })).toBeNull();
    expect(shortcutLabel("CommandOrControl+Shift+K")).toMatch(/K$/);
  });
});
