import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { call, errorMessage } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { OptionInput } from "../../lib/chords/engine";

/** What FL's "R9 Chords Link" MIDI script reported about this FL version. */
export interface FlCapabilities {
  api?: number;
  /** "cut-paste" = the current Link script; anything else = an older one still loaded. */
  mode?: string;
  /** FL's channel names (for picking the chords instrument). */
  channels?: string[];
  pattern?: string;
}

export interface LinkStatus {
  portReady: boolean;
  portError: string | null;
  fl: FlCapabilities | null;
  seenAgo: number | null;
  lastRun: RunResult | null;
  shortcut: string;
  shortcutError: string | null;
  scriptInstalled: boolean;
  scriptUpToDate: boolean;
  canPressKeys: boolean;
  chordChannel: string;
  newPattern: boolean;
}

export interface RunResult {
  ok: boolean;
  message?: string;
  pattern?: number;
  pattern_name?: string;
  chords?: string[];
  key?: string;
  needs_channel?: boolean;
  channel?: string;
}

interface LinkSettings {
  shortcut: string;
  options: Record<string, unknown>;
  chordChannel: string;
  newPattern: boolean;
}

/** The page's options in the FL script's names. */
export function toScriptOptions(options: OptionInput): Record<string, unknown> {
  const out: Record<string, unknown> = {
    style: options.style,
    spice: options.spice,
    mood: options.mood,
    extensions: options.extensions,
    variation: options.variation,
    change: options.change,
    voicing: options.voicing,
    rhythm: options.rhythm,
    voices: options.voices,
    register: options.register,
    strict_key: options.strictKey,
    key_root: options.keyRoot,
    key_mode: options.keyMode,
  };
  for (const key of Object.keys(out)) if (out[key] === undefined || out[key] === null) delete out[key];
  return out;
}

const MAC = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform || navigator.userAgent);

/** "CommandOrControl+Shift+K" -> "⌘ ⇧ K" (macOS) or "Ctrl Shift K". */
export function shortcutLabel(accelerator: string): string {
  if (!accelerator) return "";
  return accelerator
    .split("+")
    .map((part) => {
      const p = part.toLowerCase();
      if (p === "commandorcontrol" || p === "cmdorctrl") return MAC ? "⌘" : "Ctrl";
      if (p === "command" || p === "cmd" || p === "super") return MAC ? "⌘" : "Win";
      if (p === "control" || p === "ctrl") return MAC ? "⌃" : "Ctrl";
      if (p === "shift") return MAC ? "⇧" : "Shift";
      if (p === "alt" || p === "option") return MAC ? "⌥" : "Alt";
      return part.length === 1 ? part.toUpperCase() : part;
    })
    .join(" ");
}

/** A keydown -> accelerator ("CommandOrControl+Shift+K"), or null while only
 *  modifiers are held. Uses the physical key (event.code), never event.key:
 *  with Option held macOS reports dead keys ("Dead") and accented letters. */
export function acceleratorFromEvent(event: KeyboardEvent | React.KeyboardEvent): string | null {
  const code = (event as KeyboardEvent).code ?? "";
  if (!code || /^(Shift|Control|Alt|Meta|OS|CapsLock|Fn)/.test(code)) return null;
  const parts: string[] = [];
  if (event.metaKey || event.ctrlKey) parts.push("CommandOrControl");
  if (event.altKey) parts.push("Alt");
  if (event.shiftKey) parts.push("Shift");
  if (!parts.length) return null; // a shortcut needs at least one modifier
  const name = code.startsWith("Key") ? code.slice(3) : code.startsWith("Digit") ? code.slice(5) : code;
  return [...parts, name].join("+");
}

/** FL Studio already uses these in the piano roll or globally. */
const FL_TAKEN = new Set(["CommandOrControl+Alt+Y", "CommandOrControl+S", "CommandOrControl+Z", "CommandOrControl+C", "CommandOrControl+V", "CommandOrControl+X"]);
export const clashesWithFl = (accelerator: string) => FL_TAKEN.has(accelerator);

export function useFlLink(options: OptionInput, notify: (message: string, error?: boolean) => void) {
  const [status, setStatus] = useState<LinkStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const saved = useRef<string>("");

  const refresh = useCallback(async () => {
    if (!isTauri()) return;
    try {
      setStatus(await call<LinkStatus>("fl_link_status"));
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify]);

  const describe = useCallback((result: RunResult) => {
    if (result.ok) {
      notify(`${t("Chords written to")} ${result.pattern_name ?? ""}${result.channel ? ` (${result.channel})` : ""}: ${(result.chords ?? []).join(" – ")}`);
    } else {
      notify(result.message ?? t("FL Studio could not write the chords."), true);
    }
  }, [notify]);

  useEffect(() => {
    // Ask FL quietly on open: when it answers, the card simply says "Ready".
    if (isTauri()) void call<LinkStatus>("fl_link_ping").then(setStatus).catch(() => void refresh());
    else void refresh();
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen<RunResult>("chords-link-result", (event) => {
        describe(event.payload);
        void refresh();
      }).then((f) => {
        if (alive) off = f;
        else f();
      }),
    );
    return () => {
      alive = false;
      off?.();
    };
  }, [refresh, describe]);

  // The shortcut uses what is set on this page (saved shortly after a change).
  useEffect(() => {
    if (!isTauri() || !status) return;
    const scriptOptions = toScriptOptions(options);
    const key = JSON.stringify(scriptOptions);
    if (key === saved.current) return;
    const timer = window.setTimeout(() => {
      saved.current = key;
      void call<LinkStatus>("chords_save_link_settings", {
        settings: { shortcut: status.shortcut, options: scriptOptions, chordChannel: status.chordChannel, newPattern: status.newPattern } satisfies LinkSettings,
      })
        .then(setStatus)
        .catch(() => {});
    }, 500);
    return () => window.clearTimeout(timer);
  }, [options, status]);

  const save = useCallback(
    async (patch: Partial<LinkSettings>) => {
      const settings: LinkSettings = {
        shortcut: status?.shortcut ?? "",
        options: toScriptOptions(options),
        chordChannel: status?.chordChannel ?? "",
        newPattern: status?.newPattern ?? true,
        ...patch,
      };
      const next = await call<LinkStatus>("chords_save_link_settings", { settings });
      setStatus(next);
      return next;
    },
    [options, status],
  );

  const setChordChannel = useCallback(
    async (chordChannel: string) => {
      try {
        await save({ chordChannel });
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify, save],
  );

  const setNewPattern = useCallback(
    async (newPattern: boolean) => {
      try {
        await save({ newPattern });
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify, save],
  );

  /** While recording a new shortcut the current one must not fire. */
  const pauseShortcut = useCallback(async (paused: boolean) => {
    if (isTauri()) await call("fl_link_pause_shortcut", { paused }).catch(() => {});
  }, []);

  const allowKeys = useCallback(async () => {
    try {
      const allowed = await call<boolean>("fl_link_allow_keys");
      if (!allowed) notify(t("Turn on R9-CLOUD in System Settings > Privacy & Security > Accessibility."));
      void refresh();
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify, refresh]);

  const setShortcut = useCallback(
    async (shortcut: string) => {
      try {
        await save({ shortcut });
        notify(shortcut ? `${t("Shortcut set")}: ${shortcutLabel(shortcut)}` : t("Shortcut removed"));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify, save],
  );

  const install = useCallback(async () => {
    try {
      setStatus(await call<LinkStatus>("fl_link_install"));
      notify(t("R9 Chords Link added to FL Studio's MIDI scripts."));
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify]);

  const ping = useCallback(async () => {
    setBusy(true);
    try {
      const next = await call<LinkStatus>("fl_link_ping");
      setStatus(next);
      if (!next.fl || (next.seenAgo ?? 99) > 5) notify(t("FL Studio did not answer. Check the MIDI settings steps."), true);
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
    }
  }, [notify]);

  const run = useCallback(async () => {
    setBusy(true);
    try {
      describe(await call<RunResult>("fl_link_run"));
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
      void refresh();
    }
  }, [describe, notify, refresh]);

  return { status, busy, refresh, setShortcut, setChordChannel, setNewPattern, pauseShortcut, allowKeys, install, ping, run };
}
