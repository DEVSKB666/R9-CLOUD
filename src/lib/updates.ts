import { useSyncExternalStore } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { call, errorMessage } from "./api";
import { t } from "./i18n";
import { playChime } from "./chime";

/** "0.2.0", "v0.3.0-beta.1". Prerelease sorts before its release. */
export function compareVersions(a: string, b: string): number {
  const parse = (v: string) => {
    const [core, pre = ""] = v.trim().replace(/^v/, "").split("-", 2);
    const nums = (core ?? "").split(".").map((n) => Number.parseInt(n, 10) || 0);
    while (nums.length < 3) nums.push(0);
    return { nums, pre };
  };
  const x = parse(a);
  const y = parse(b);
  for (let i = 0; i < 3; i++) if (x.nums[i] !== y.nums[i]) return x.nums[i]! < y.nums[i]! ? -1 : 1;
  if (x.pre === y.pre) return 0;
  if (!x.pre) return 1;
  if (!y.pre) return -1;
  return x.pre.localeCompare(y.pre, undefined, { numeric: true });
}

export type Channel = "stable" | "beta";
export type UpdateStatus = "idle" | "checking" | "upToDate" | "available" | "downloading" | "ready" | "error";

export interface UpdateState {
  status: UpdateStatus;
  current: string;
  available: { version: string; notes: string; date?: string | null } | null;
  progress: { downloaded: number; total: number | null };
  error: string;
  checkedAt: number;
  /** The channel the Admin set as default; the user may choose another. */
  defaultChannel: Channel;
  channel: Channel;
  /** Set by the Admin: an app older than this must update before it is used. */
  minimumVersion: string;
  /** The newest release the server knows of (from desktop-status). */
  latestKnown: string;
  autoCheck: boolean;
  /** A sound when an update is found or ready to install. */
  sound: boolean;
}

const CHANNEL_KEY = "r9.updates.channel";
const NOTIFIED_KEY = "r9.updates.notified";
const AUTO_KEY = "r9.updates.auto";
const SOUND_KEY = "r9.updates.sound";
// desktop-status (every 30 s) announces a new release at once; these checks
// are the backstop when the server cannot be reached.
const EVERY = 30 * 60 * 1000;
const FOCUS_GAP = 10 * 60 * 1000;

/** The updater's error codes, in words. */
export function updateError(message: string) {
  if (message.includes("UPDATE_SERVER_UNREACHABLE")) return t("Could not reach the update server. Check your internet connection and try again.");
  if (message.includes("UPDATE_SIGNATURE_INVALID")) return t("The download did not pass the signature check, so it was not installed. Try again later.");
  return message;
}

function stored<T extends string>(key: string, allowed: readonly T[]): T | null {
  try {
    const value = localStorage.getItem(key);
    return allowed.includes(value as T) ? (value as T) : null;
  } catch {
    return null;
  }
}

let state: UpdateState = {
  status: "idle",
  current: "",
  available: null,
  progress: { downloaded: 0, total: null },
  error: "",
  checkedAt: 0,
  defaultChannel: "stable",
  channel: stored(CHANNEL_KEY, ["stable", "beta"] as const) ?? "stable",
  minimumVersion: "",
  latestKnown: "",
  autoCheck: stored(AUTO_KEY, ["on", "off"] as const) !== "off",
  sound: stored(SOUND_KEY, ["on", "off"] as const) !== "off",
};
const listeners = new Set<() => void>();
function set(patch: Partial<UpdateState>) {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}
export function getUpdateState() {
  return state;
}
export function useUpdates() {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => state,
  );
}

/** True when the Admin requires a newer version than this one. */
export function updateRequired(s: Pick<UpdateState, "current" | "minimumVersion"> = state) {
  return !!s.current && !!s.minimumVersion && compareVersions(s.current, s.minimumVersion) < 0;
}

/** What desktop-status says: the default channel, the minimum version and the newest release. */
export function configureUpdates(
  info:
    | {
        channel?: string;
        minimumVersion?: string;
        latest?: { version?: string } | null;
        latestByChannel?: Partial<Record<Channel, { version?: string } | null>>;
      }
    | undefined,
) {
  if (!info) return;
  const defaultChannel: Channel = info.channel === "beta" ? "beta" : "stable";
  const chosen = stored(CHANNEL_KEY, ["stable", "beta"] as const);
  const channel = chosen ?? defaultChannel;
  // The newest release on the channel this app follows, not only the default one.
  const latestKnown = (info.latestByChannel ? info.latestByChannel[channel]?.version : info.latest?.version) ?? "";
  const newer = latestKnown && latestKnown !== state.latestKnown;
  set({ defaultChannel, channel, minimumVersion: info.minimumVersion ?? "", latestKnown });
  // A release published while the app is open: look now instead of in six hours.
  if (newer && state.current && compareVersions(latestKnown, state.current) > 0 && state.autoCheck) void checkForUpdates();
}

export function setChannel(channel: Channel) {
  try {
    localStorage.setItem(CHANNEL_KEY, channel);
  } catch {
    /* storage unavailable */
  }
  set({ channel, available: null, status: "idle" });
  void checkForUpdates();
}

export function setUpdateSound(on: boolean) {
  try {
    localStorage.setItem(SOUND_KEY, on ? "on" : "off");
  } catch {
    /* storage unavailable */
  }
  set({ sound: on });
  if (on) playChime();
}

export function setAutoCheck(on: boolean) {
  try {
    localStorage.setItem(AUTO_KEY, on ? "on" : "off");
  } catch {
    /* storage unavailable */
  }
  set({ autoCheck: on });
}

let checking: Promise<void> | null = null;
export function checkForUpdates(): Promise<void> {
  if (!isTauri()) return Promise.resolve();
  if (state.status === "downloading" || state.status === "ready") return Promise.resolve();
  checking ??= (async () => {
    set({ status: "checking", error: "" });
    try {
      const found = await call<{ version: string; current: string; notes: string; date?: string | null } | null>("update_check", { channel: state.channel });
      set({
        status: found ? "available" : "upToDate",
        available: found ? { version: found.version, notes: found.notes, date: found.date } : null,
        current: found?.current || state.current,
        checkedAt: Date.now(),
      });
      if (found) notifyOnce(found.version);
    } catch (e) {
      set({ status: "error", error: updateError(errorMessage(e)), checkedAt: Date.now() });
    } finally {
      checking = null;
    }
  })();
  return checking;
}

/**
 * Says so once per new version: with the app in front, a chime next to the
 * banner; in the background, a system notification (a Windows toast, macOS
 * Notification Center), which makes its own sound.
 */
function notifyOnce(version: string) {
  try {
    if (localStorage.getItem(NOTIFIED_KEY) === version) return;
    localStorage.setItem(NOTIFIED_KEY, version);
  } catch {
    return;
  }
  alert(t("R9 CLOUD update available"), `${t("Version")} ${version} ${t("is ready. Open R9 CLOUD to install it.")}`);
}

function alert(title: string, body: string) {
  if (document.hasFocus()) {
    if (state.sound) playChime();
    return;
  }
  void call("update_notify", { title, body }).catch(() => {
    if (state.sound) playChime();
  });
}

/** Downloads and installs; the app keeps running until `restartIntoUpdate`. */
export async function installUpdate() {
  if (!isTauri() || state.status === "downloading") return;
  set({ status: "downloading", progress: { downloaded: 0, total: null }, error: "" });
  const { listen } = await import("@tauri-apps/api/event");
  const stop = await listen<{ downloaded: number; total: number | null; done: boolean }>("update-progress", (event) => {
    if (!event.payload.done) set({ progress: { downloaded: event.payload.downloaded, total: event.payload.total } });
  });
  try {
    const installed = await call<boolean>("update_install", { channel: state.channel });
    set(installed ? { status: "ready" } : { status: "upToDate", available: null });
    if (installed) alert(t("R9 CLOUD update installed"), t("Restart R9 CLOUD to use the new version."));
  } catch (e) {
    // The installed version is untouched; the user can try again.
    set({ status: "error", error: updateError(errorMessage(e)) });
  } finally {
    stop();
  }
}

export function restartIntoUpdate() {
  void call("update_restart").catch(() => {});
}

let started = false;
/** Reads the running version and checks on launch, every 6 hours and on focus (at most every 30 minutes). */
export function startUpdateChecks() {
  if (started || !isTauri() || import.meta.env.DEV) return;
  started = true;
  void import("@tauri-apps/api/app")
    .then(({ getVersion }) => getVersion())
    .then((current) => set({ current }))
    .catch(() => {})
    .finally(() => {
      if (state.autoCheck) void checkForUpdates();
    });
  window.setInterval(() => state.autoCheck && void checkForUpdates(), EVERY);
  window.addEventListener("focus", () => {
    if (state.autoCheck && Date.now() - state.checkedAt > FOCUS_GAP) void checkForUpdates();
  });
}

/** For tests. */
export function resetUpdatesForTest(patch: Partial<UpdateState> = {}) {
  started = false;
  checking = null;
  state = { ...state, status: "idle", available: null, error: "", checkedAt: 0, minimumVersion: "", latestKnown: "", current: "", ...patch };
}
