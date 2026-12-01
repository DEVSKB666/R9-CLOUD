import { useCallback, useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { call, errorMessage } from "../../lib/api";
import type { Transfer } from "../../hooks/useDelivery";
import { cancelStems, isRunning, startStems, takeResult, useStemsJob } from "./stemsJob";

export type StemName = "drums" | "bass" | "instruments" | "vocals";
export const STEMS: StemName[] = ["drums", "bass", "instruments", "vocals"];

/** What happens to sound that none of the chosen stems cover. */
export type Leftover = "track" | "instruments" | "drop";

export interface FeatureStatus {
  installed: boolean;
  runtime: boolean;
  model: boolean;
  platform: string;
  supported: boolean;
}
export interface StemFile {
  name: string;
  path: string;
  peaks: number[];
  duration: number;
}
export interface StemSet {
  folder: string;
  title: string;
  stems: StemFile[];
  created?: string | null;
  hq: boolean;
}
export interface HistoryItem {
  folder: string;
  title: string;
  created?: string | null;
  stems: number;
  names?: string[];
  duration?: number | null;
  hq?: boolean;
  thumbs?: Record<string, number[]> | null;
}
export type JobStage =
  | "decoding"
  | "loading"
  | "separating"
  | "refining"
  | "writing"
  | "done"
  | "error"
  | "cancelled";
export interface JobProgress {
  jobId: string;
  stage: JobStage;
  done?: number;
  total?: number;
  song?: string;
  result?: StemSet;
  error?: string;
}
export interface PlayerStatus {
  playing: boolean;
  position: number;
  duration: number;
  tracks: number;
  looping: boolean;
}
export interface Lane {
  gain: number;
  mute: boolean;
  solo: boolean;
}

/** Backend `Options`: which stems and how leftovers are written. */
export function buildOptions(stems: StemName[], leftover: Leftover, hq: boolean) {
  const mode =
    leftover === "track"
      ? { kind: "extra_residual" }
      : leftover === "instruments"
        ? { kind: "residual_into", stem: "instruments" }
        : { kind: "selected_only" };
  return { stems, mode, hq };
}

/** Overall 0–1 progress across the job's stages. */
export function jobFraction(job: JobProgress | null): number {
  if (!job) return 0;
  if (job.stage === "done") return 1;
  if (job.stage === "writing") return 0.97;
  if (job.stage === "decoding") return 0.02;
  if (job.stage === "loading") return 0.05;
  if (job.stage === "error" || job.stage === "cancelled") return 0;
  const total = job.total || 1;
  return 0.05 + 0.9 * Math.min(1, (job.done ?? 0) / total);
}

export function useStems(notify: (message: string, error?: boolean) => void) {
  const shared = useStemsJob();
  const [status, setStatus] = useState<FeatureStatus | null>(null);
  const [installing, setInstalling] = useState(false);
  const [transfers, setTransfers] = useState<Record<string, Transfer>>({});
  const [set, setSet] = useState<StemSet | null>(null);
  const [history, setHistory] = useState<HistoryItem[]>([]);
  const [lanes, setLanes] = useState<Lane[]>([]);
  const [player, setPlayer] = useState<PlayerStatus | null>(null);

  const refreshHistory = useCallback(async () => {
    try {
      setHistory(await call<HistoryItem[]>("stems_history"));
    } catch {
      setHistory([]);
    }
  }, []);

  useEffect(() => {
    void call<FeatureStatus>("stems_status")
      .then(setStatus)
      .catch((e) => notify(errorMessage(e), true));
  }, [notify]);

  // Refresh history on open and whenever a split finishes.
  useEffect(() => {
    void refreshHistory();
  }, [refreshHistory, shared.historyVersion]);

  const loadSet = useCallback(
    async (next: StemSet) => {
      setSet(next);
      setLanes(next.stems.map(() => ({ gain: 1, mute: false, solo: false })));
      try {
        setPlayer(await call<PlayerStatus>("stem_player_load", { paths: next.stems.map((s) => s.path) }));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify],
  );

  // A split finished (here or while on another page): open it in the mixer.
  useEffect(() => {
    if (!shared.unseen) return;
    const result = takeResult();
    if (result) void loadSet(result);
  }, [shared.unseen, loadSet]);

  useEffect(() => {
    if (shared.job?.stage === "error" && shared.job.error) notify(shared.job.error, true);
  }, [shared.job, notify]);

  useEffect(() => {
    if (!isTauri()) return;
    const transfer = listen<Transfer>("transfer-progress", (e) => {
      if (e.payload.id.startsWith("stems-"))
        setTransfers((v) => ({ ...v, [e.payload.id]: e.payload }));
    });
    return () => {
      void transfer.then((f) => f());
    };
  }, []);

  // Poll the transport while stems are loaded.
  useEffect(() => {
    if (!set) return;
    let alive = true;
    const tick = async () => {
      try {
        const next = await call<PlayerStatus>("stem_player_status");
        if (alive) setPlayer(next);
      } catch {
        /* player not ready */
      }
    };
    const id = window.setInterval(tick, 80);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, [set]);

  useEffect(
    () => () => {
      void call("stem_player_control", { action: "pause" }).catch(() => {});
    },
    [],
  );

  const install = useCallback(async () => {
    setInstalling(true);
    try {
      setStatus(await call<FeatureStatus>("stems_install"));
      notify("Stem separation is ready.");
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setInstalling(false);
    }
  }, [notify]);

  const start = useCallback(
    async (path: string, stems: StemName[], leftover: Leftover, hq: boolean) => {
      try {
        void call("stem_player_control", { action: "pause" }).catch(() => {});
        setSet(null);
        await startStems(path, buildOptions(stems, leftover, hq));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify],
  );

  const open = useCallback(
    async (folder: string) => {
      try {
        await loadSet(await call<StemSet>("stems_open", { folder }));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [loadSet, notify],
  );

  const remove = useCallback(
    async (folder: string) => {
      try {
        await call("stems_delete", { folder });
        if (set?.folder === folder) setSet(null);
        await refreshHistory();
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify, refreshHistory, set],
  );

  const control = useCallback(
    async (action: string, value?: number) => {
      try {
        setPlayer(await call<PlayerStatus>("stem_player_control", { action, value: value ?? null }));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify],
  );

  const setLane = useCallback((index: number, patch: Partial<Lane>) => {
    setLanes((current) => {
      const next = current.map((lane, i) => (i === index ? { ...lane, ...patch } : lane));
      const lane = next[index];
      if (lane) void call("stem_player_track", { index, ...lane }).catch(() => {});
      return next;
    });
  }, []);

  return {
    status,
    installing,
    transfers,
    job: shared.job,
    song: shared.song,
    set,
    history,
    lanes,
    player,
    running: isRunning(shared.job),
    install,
    start,
    cancel: cancelStems,
    open,
    remove,
    control,
    setLane,
    refreshHistory,
    clear: () => {
      setSet(null);
      void call("stem_player_control", { action: "unload" }).catch(() => {});
    },
  };
}
