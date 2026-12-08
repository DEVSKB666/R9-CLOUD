import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { call, remote } from "../lib/api";
import type { Session, Settings, Stats } from "../lib/types";

/** A pack shown on the preload screen ("what's new"). */
export type NewsPack = { id: string; name: string; count: number; coverAssetId?: string | null; color?: string | null; new: boolean };
export type News = { packs: NewsPack[]; newSounds: number; firstVisit: boolean };

export type BootResult = {
  settings: Settings | null;
  session: Session | null;
  stats: Stats | null;
  offline: boolean;
  news: News | null;
};

export type StepState = "pending" | "running" | "done" | "failed";
export type Step = { id: string; label: string; state: StepState; detail?: string };
/** The catalog sync as the preload screen shows it. */
export type SyncView = { active: boolean; percent: number; added: number; known: boolean };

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

/** Without a first catalog page by then, the server is out of reach: open. */
export const NO_SYNC_WAIT_MS = 8000;
/** The "Open now" button appears after this while a sync is running. */
export const SKIP_AFTER_MS = 5000;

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
 * once when the app mounts so it runs while the intro plays. The app opens with
 * the newest sounds: it waits for the catalog sync (showing its progress and
 * then what is new), unless the server cannot be reached, which opens the
 * saved library after NO_SYNC_WAIT_MS, or the user chooses to open now (the
 * sync then finishes in the background). Failures are reported per step and
 * the app still opens.
 */
export function useBootTasks() {
  const [steps, setSteps] = useState<Step[]>([
    { id: "settings", label: "Preferences", state: "pending" },
    { id: "session", label: "Account", state: "pending" },
    { id: "library", label: "Sound library", state: "pending" },
    { id: "sync", label: "Cloud catalog", state: "pending" },
  ]);
  const [result, setResult] = useState<BootResult | null>(null);
  const [sync, setSync] = useState<SyncView>({ active: false, percent: 0, added: 0, known: false });
  const [canSkip, setCanSkip] = useState(false);
  const started = useRef(false);
  const skipRef = useRef<() => void>(() => {});

  useEffect(() => {
    if (started.current) return;
    started.current = true;
    const out: BootResult = { settings: null, session: null, stats: null, offline: false, news: null };
    let finished = false;
    let local = false;
    let synced = false;
    let reached = false;
    const timers: ReturnType<typeof setTimeout>[] = [];
    let poll: ReturnType<typeof setInterval> | undefined;
    const finish = () => {
      if (finished) return;
      finished = true;
      clearInterval(poll);
      timers.forEach(clearTimeout);
      setResult({ ...out });
    };
    // Once the library is read and the sync settled: load what's new, then open.
    const settle = () => {
      if (!local || finished) return;
      void withTimeout(call<News>("whats_new"), 3000)
        .then((news) => { out.news = news; })
        .catch(() => {})
        .finally(finish);
    };
    skipRef.current = () => { if (local) finish(); };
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
    void run("session", () => call<Session>("get_session"), 6000).then((v) => {
      out.session = v;
      prefetch(v);
    });
    // The sync is not cut off by a timer: a first install pages through the
    // whole catalog. Its progress is read while it runs.
    void run("sync", () => call("refresh_catalog"), 10 * 60_000).then((v) => {
      out.offline = v === null;
      synced = true;
      settle();
    });
    poll = setInterval(() => {
      void call<SyncView>("catalog_sync_progress")
        .then((p) => {
          if (p.known) reached = true;
          setSync(p);
        })
        .catch(() => {});
    }, 400);
    timers.push(setTimeout(() => setCanSkip(true), SKIP_AFTER_MS));
    timers.push(setTimeout(() => {
      // No catalog page yet: offline or the server is down. Open what we have.
      if (!reached && !synced) {
        out.offline = true;
        settle();
      }
    }, NO_SYNC_WAIT_MS));
    void Promise.all([
      run("settings", () => call<Settings>("get_settings"), 3000).then((v) => { out.settings = v; }),
      run("library", () => call<Stats>("library_stats"), 4000).then((v) => { out.stats = v; }),
    ]).then(() => {
      local = true;
      if (synced) settle();
    });
    // No cleanup: the work runs once per app start (StrictMode mounts twice;
    // `finish` stops the timers).
  }, []);

  const skip = useCallback(() => skipRef.current(), []);
  return { steps, result, sync, canSkip, skip };
}
