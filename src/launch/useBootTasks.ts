import { useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { call, remote } from "../lib/api";
import type { Session, Settings, Stats } from "../lib/types";

export type BootResult = {
  settings: Settings | null;
  session: Session | null;
  stats: Stats | null;
  offline: boolean;
};

export type StepState = "pending" | "running" | "done" | "failed";
export type Step = { id: string; label: string; state: StepState; detail?: string };

/**
 * Pages read cached backend data first, so fetch what they need while the intro
 * plays: opening any page right after launch then shows data at once. Fire and
 * forget; failures only mean that page fetches on open as before.
 */
const PREFETCH_ALL = ["/v1/artists"];
function prefetch(session: Session | null) {
  if (!session?.authenticated) return;
  for (const path of PREFETCH_ALL) void remote("GET", path).catch(() => {});
}

/** Longest the app ever waits for start-up work. */
const MAX_WAIT_MS = 8000;

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("timeout")), ms);
    promise.then(
      (value) => { clearTimeout(timer); resolve(value); },
      (error) => { clearTimeout(timer); reject(error); },
    );
  });
}

/**
 * The real start-up work (preferences, account, library, catalog sync), started
 * once when the app mounts so it runs while the intro plays. The app opens as
 * soon as the work on this computer (preferences, library) is done: the account
 * check and the catalog sync need the internet, so they carry on in the
 * background (the app shows the library it already has meanwhile) instead of
 * holding the window for up to MAX_WAIT_MS when offline. Failures are reported
 * per step and the app still opens.
 */
export function useBootTasks() {
  const [steps, setSteps] = useState<Step[]>([
    { id: "settings", label: "Preferences", state: "pending" },
    { id: "session", label: "Account", state: "pending" },
    { id: "library", label: "Sound library", state: "pending" },
    { id: "sync", label: "Cloud catalog", state: "pending" },
  ]);
  const [result, setResult] = useState<BootResult | null>(null);
  const started = useRef(false);

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    const out: BootResult = { settings: null, session: null, stats: null, offline: false };
    let finished = false;
    const finish = () => {
      if (finished) return;
      finished = true;
      setResult({ ...out });
    };
    const set = (id: string, state: StepState) => setSteps((list) => list.map((s) => (s.id === id ? { ...s, state } : s)));
    const run = async <T,>(id: string, task: () => Promise<T>, ms: number) => {
      set(id, "running");
      try {
        const value = await withTimeout(task(), ms);
        set(id, "done");
        return value;
      } catch {
        set(id, "failed");
        return null;
      }
    };
    if (!isTauri()) {
      setSteps((list) => list.map((s) => ({ ...s, state: "done" })));
      finish();
      return;
    }
    const cap = setTimeout(finish, MAX_WAIT_MS);
    // Online work: started now, never waited on.
    void run("session", () => call<Session>("get_session"), 6000).then((v) => {
      out.session = v;
      prefetch(v);
    });
    void run("sync", () => call("refresh_catalog"), 6500).then((v) => { out.offline = v === null; });
    // Work on this computer: the app opens when it is done.
    void Promise.all([
      run("settings", () => call<Settings>("get_settings"), 3000).then((v) => { out.settings = v; }),
      run("library", () => call<Stats>("library_stats"), 4000).then((v) => { out.stats = v; }),
    ]).then(() => {
      clearTimeout(cap);
      finish();
    });
  }, []);

  return { steps, result };
}
