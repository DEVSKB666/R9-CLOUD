import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { call, errorMessage } from "../../api";
import type { Transfer } from "../../hooks/useDelivery";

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
  const total = job.total || 1;
  return 0.05 + 0.9 * Math.min(1, (job.done ?? 0) / total);
}

export function useStems(notify: (message: string, error?: boolean) => void) {
  const [status, setStatus] = useState<FeatureStatus | null>(null);
  const [installing, setInstalling] = useState(false);
  const [transfers, setTransfers] = useState<Record<string, Transfer>>({});
  const [job, setJob] = useState<JobProgress | null>(null);
  const [set, setSet] = useState<StemSet | null>(null);
  const [history, setHistory] = useState<HistoryItem[]>([]);
  const [lanes, setLanes] = useState<Lane[]>([]);
  const [player, setPlayer] = useState<PlayerStatus | null>(null);
  const jobId = useRef<string | null>(null);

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
    void refreshHistory();
  }, [notify, refreshHistory]);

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

  useEffect(() => {
    if (!isTauri()) return;
    const transfer = listen<Transfer>("transfer-progress", (e) => {
      if (e.payload.id.startsWith("stems-"))
        setTransfers((v) => ({ ...v, [e.payload.id]: e.payload }));
    });
    const progress = listen<JobProgress>("stems-progress", (e) => {
      if (e.payload.jobId !== jobId.current) return;
      setJob(e.payload);
      if (e.payload.stage === "done" && e.payload.result) {
        jobId.current = null;
        void loadSet(e.payload.result);
        void refreshHistory();
      } else if (e.payload.stage === "error") {
        jobId.current = null;
        notify(e.payload.error ?? "Separation failed", true);
      } else if (e.payload.stage === "cancelled") {
        jobId.current = null;
      }
    });
    return () => {
      void transfer.then((f) => f());
      void progress.then((f) => f());
    };
  }, [loadSet, notify, refreshHistory]);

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
        const id = await call<string>("stems_start", {
          path,
          options: buildOptions(stems, leftover, hq),
        });
        jobId.current = id;
        setJob({ jobId: id, stage: "decoding" });
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify],
  );

  const cancel = useCallback(() => {
    if (jobId.current) void call("stems_cancel", { jobId: jobId.current });
  }, []);

  const open = useCallback(
    async (folder: string) => {
      try {
        await loadSet(await call<StemSet>("stems_open", { folder }));
        setJob(null);
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [loadSet, notify],
  );

  const control = useCallback(async (action: string, value?: number) => {
    try {
      setPlayer(await call<PlayerStatus>("stem_player_control", { action, value: value ?? null }));
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify]);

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
    job,
    set,
    history,
    lanes,
    player,
    running: !!job && !["done", "error", "cancelled"].includes(job.stage),
    install,
    start,
    cancel,
    open,
    control,
    setLane,
    refreshHistory,
    clear: () => {
      setSet(null);
      setJob(null);
      void call("stem_player_control", { action: "unload" }).catch(() => {});
    },
  };
}
