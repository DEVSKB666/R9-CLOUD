import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { call, errorMessage } from "../../lib/api";
import { t } from "../../lib/i18n";
import type { OptionInput } from "../../lib/chords/engine";

/** What FL's "R9 Chords Link" MIDI script reported about this FL version. */
export interface FlCapabilities {
  api?: number;
  /** "menu" = the current Link script; anything else = an older one still loaded. */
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
  /** Another piano roll script sorts after R9's in FL's Scripts menu. */
  menuProblem: string | null;
  chordChannel: string;
  /** FL Studio has been opened on this computer. */
  flFound?: boolean;
  /** Windows: the loopMIDI ports are missing. */
  needsLoopMidi?: boolean;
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
  elapsed_ms?: number;
}

/** One press of the shortcut, for the page's recent list. */
export interface RunRecord extends RunResult {
  at: number;
}

interface LinkSettings {
  shortcut: string;
  options: Record<string, unknown>;
  chordChannel: string;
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
    velocity: options.velocity,
    humanize: options.humanize,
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

const HISTORY = "r9.chords.history.v1";
const HISTORY_MAX = 8;

function loadHistory(): RunRecord[] {
  try {
    const list = JSON.parse(localStorage.getItem(HISTORY) ?? "[]");
    return Array.isArray(list) ? list.slice(0, HISTORY_MAX) : [];
  } catch {
    return [];
  }
}

/** "Made Bass Chords on Serum" in the app's language. */
export function runMessage(result: RunResult): string {
  if (!result.ok) return result.message ?? t("FL Studio could not write the chords.");
  const made = result.channel ? t("Made {pattern} on {channel}") : t("Made {pattern}");
  return made.replace("{pattern}", result.pattern_name ?? t("a new pattern")).replace("{channel}", result.channel ?? "");
}

export function useFlLink(options: OptionInput, notify: (message: string, error?: boolean) => void) {
  const [status, setStatus] = useState<LinkStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [settingUp, setSettingUp] = useState(false);
  const [history, setHistory] = useState<RunRecord[]>(loadHistory);
  const [savedAt, setSavedAt] = useState(0);
  const saved = useRef<string>("");
  const latest = useRef<LinkStatus | null>(null);
  latest.current = status;

  const refresh = useCallback(async () => {
    if (!isTauri()) return;
    try {
      setStatus(await call<LinkStatus>("fl_link_status"));
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify]);

  const report = useCallback(
    (result: RunResult) => {
      notify(runMessage(result), !result.ok);
      setHistory((list) => {
        const next = [{ ...result, at: Date.now() }, ...list].slice(0, HISTORY_MAX);
        try {
          localStorage.setItem(HISTORY, JSON.stringify(next));
        } catch {
          /* storage unavailable */
        }
        return next;
      });
    },
    [notify],
  );

  useEffect(() => {
    // Ask FL quietly on open: when it answers, the card simply says connected.
    if (isTauri()) void call<LinkStatus>("fl_link_ping").then(setStatus).catch(() => void refresh());
    else void refresh();
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    let alive = true;
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen<RunResult>("chords-link-result", (event) => {
        report(event.payload);
        void refresh();
      }).then((f) => {
        if (alive) off = f;
        else f();
      }),
    );
    // FL may open after this page: look again now and then.
    // Only while the window is on screen; a hidden window has nothing to show.
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void refresh();
    }, 5000);
    return () => {
      alive = false;
      off?.();
      window.clearInterval(timer);
    };
  }, [refresh, report]);

  // The shortcut uses the style set on this page (saved shortly after a change).
  useEffect(() => {
    if (!isTauri() || !status) return;
    const scriptOptions = toScriptOptions(options);
    const key = JSON.stringify(scriptOptions);
    if (key === saved.current) return;
    const first = saved.current === ""; // on open: sync quietly
    const timer = window.setTimeout(() => {
      saved.current = key;
      // The shortcut or instrument may have changed meanwhile: send the latest.
      const now = latest.current ?? status;
      void call<LinkStatus>("chords_save_link_settings", {
        settings: { shortcut: now.shortcut, options: scriptOptions, chordChannel: now.chordChannel } satisfies LinkSettings,
      })
        .then((next) => {
          setStatus(next);
          if (!first) setSavedAt(Date.now());
        })
        .catch((e) => notify(errorMessage(e), true));
    }, 400);
    return () => window.clearTimeout(timer);
    // Only option changes save here; status is read through `latest`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [options, status === null, notify]);

  const save = useCallback(
    async (patch: Partial<LinkSettings>) => {
      const settings: LinkSettings = {
        shortcut: status?.shortcut ?? "",
        options: toScriptOptions(options),
        chordChannel: status?.chordChannel ?? "",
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
        notify(chordChannel ? `${t("Chords go on")} ${chordChannel}` : t("Chords go on the instrument R9 picks"));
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

  const run = useCallback(async () => {
    setBusy(true);
    try {
      report(await call<RunResult>("fl_link_run"));
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setBusy(false);
      void refresh();
    }
  }, [report, notify, refresh]);

  const clearHistory = useCallback(() => {
    setHistory([]);
    try {
      localStorage.removeItem(HISTORY);
    } catch {
      /* storage unavailable */
    }
  }, []);

  // Windows: install loopMIDI, add its ports and set up FL in one go.
  const setup = useCallback(async () => {
    if (!isTauri() || settingUp) return;
    setSettingUp(true);
    try {
      setStatus(await call<LinkStatus>("fl_link_setup"));
      notify(t("FL Studio link is set up. Open FL Studio."));
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setSettingUp(false);
    }
  }, [notify, settingUp]);

  return { status, busy, history, savedAt, refresh, setShortcut, setChordChannel, pauseShortcut, run, clearHistory, setup, settingUp };
}
