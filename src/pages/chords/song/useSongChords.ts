import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { call, errorMessage } from "../../../lib/api";
import { t } from "../../../lib/i18n";
import type { KnownChord } from "../../../lib/chords/engine";
import type { Transfer } from "../../../hooks/useDelivery";
import type { Chart, ChordSpan, FlNote } from "./songChart";

export interface FeatureStatus {
  installed: boolean;
  runtime: boolean;
  model: boolean;
  supported: boolean;
}

export interface SongJob {
  jobId: string;
  stage: "decoding" | "loading" | "chords" | "beats" | "separating" | "notes" | "done" | "error" | "cancelled";
  done?: number;
  total?: number;
  title?: string;
  result?: Chart;
  error?: string;
}

export interface HistoryItem {
  file: string;
  title: string;
  created: string;
  bpm: number;
  duration: number;
}

export interface FlSong {
  path: string;
  name: string;
  seconds: number;
}

export interface FlProject {
  name: string;
  file: string;
  /** Milliseconds since 1970. */
  modified: number;
  autosave: boolean;
  songs: FlSong[];
}

/** What FL Studio has open, as FL says (see chord_ai_fl_project). */
export interface OpenProject {
  status: "closed" | "connecting" | "restart" | "open";
  title: string | null;
  project: FlProject | null;
}

export interface PlayerStatus {
  playing: boolean;
  position: number;
  duration: number;
}

export interface ImportReply {
  ok: boolean;
  message?: string;
  pattern_name?: string;
  channel?: string;
  bass_channel?: string | null;
}

/** 0..1 across the job's stages: chords take most of the time. */
export function songJobFraction(job: SongJob | null): number {
  if (!job) return 0;
  const part = job.total ? Math.min(1, (job.done ?? 0) / job.total) : 0;
  switch (job.stage) {
    case "decoding":
      return 0.03;
    case "loading":
      return 0.08;
    case "chords":
      return 0.08 + 0.42 * part;
    case "beats":
      return 0.5 + 0.08 * part;
    case "separating":
      return 0.58 + 0.34 * part;
    case "notes":
      return 0.92 + 0.07 * part;
    case "done":
      return 1;
    default:
      return 0;
  }
}

/** Where the step the job is on ends (0..1): the meter may creep up to it
 *  while the step runs, never past it. */
export function songJobCeiling(job: SongJob | null): number {
  if (!job) return 0;
  const next = job.total ? Math.min(1, ((job.done ?? 0) + 1) / job.total) : 1;
  switch (job.stage) {
    case "decoding":
      return 0.06;
    case "loading":
      return 0.08;
    case "chords":
      return 0.08 + 0.42 * next;
    case "beats":
      return 0.5 + 0.08 * next;
    case "separating":
      return 0.58 + 0.34 * next;
    case "notes":
      return 0.92 + 0.07 * next;
    case "done":
      return 1;
    default:
      return 0;
  }
}

/** One frame of the meter: catch up fast to what is done, then creep toward
 *  the end of the running step, slower the closer it gets, so it never
 *  stops, never goes back and never passes the step. */
export function creep(shown: number, done: number, ceiling: number, seconds: number): number {
  if (shown < done) return Math.min(done, shown + (done - shown) * (1 - Math.exp(-seconds / 0.18)) + 0.0005);
  const goal = done + (Math.max(ceiling, done) - done) * 0.94;
  if (shown >= goal) return shown;
  return shown + (goal - shown) * (1 - Math.exp(-seconds / 6));
}

export function useSongChords(notify: (message: string, error?: boolean) => void) {
  const [status, setStatus] = useState<FeatureStatus | null>(null);
  const [installing, setInstalling] = useState(false);
  const [transfers, setTransfers] = useState<Record<string, Transfer>>({});
  const [job, setJob] = useState<SongJob | null>(null);
  const [chart, setChart] = useState<Chart | null>(null);
  const [history, setHistory] = useState<HistoryItem[]>([]);
  const [player, setPlayer] = useState<PlayerStatus | null>(null);
  const [sending, setSending] = useState(false);
  /** undefined until FL first answers. */
  const [project, setProject] = useState<OpenProject | undefined>(undefined);
  const asking = useRef(false);
  const [rekeying, setRekeying] = useState(false);
  const loadedFile = useRef<string | null>(null);
  const refreshProject = useCallback(async () => {
    if (asking.current) return;
    asking.current = true;
    try {
      setProject(await call<OpenProject>("chord_ai_fl_project"));
    } catch {
      setProject({ status: "closed", title: null, project: null });
    } finally {
      asking.current = false;
    }
  }, []);

  const refreshHistory = useCallback(async () => {
    try {
      setHistory(await call<HistoryItem[]>("chord_ai_history"));
    } catch {
      setHistory([]);
    }
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    void call<FeatureStatus>("chord_ai_status").then(setStatus).catch(() => setStatus(null));
    void call<SongJob | null>("chord_ai_job").then((running) => running && setJob(running)).catch(() => {});
    void refreshHistory();
    const progress = listen<SongJob>("chord-ai-progress", (event) => {
      const next = event.payload;
      setJob(next.stage === "done" || next.stage === "cancelled" ? null : next);
      if (next.stage === "done" && next.result) {
        setChart(next.result);
        loadedFile.current = null;
        void refreshHistory();
      }
      if (next.stage === "error" && next.error) notify(next.error, true);
    });
    const transfer = listen<Transfer>("transfer-progress", (event) => {
      if (event.payload.id.startsWith("chords-") || event.payload.id.startsWith("stems-"))
        setTransfers((v) => ({ ...v, [event.payload.id]: event.payload }));
    });
    return () => {
      void progress.then((f) => f());
      void transfer.then((f) => f());
    };
  }, [notify, refreshHistory]);

  // What FL has open, live: asked every 3 s while a song is being picked.
  const picking = isTauri() && !!status?.installed && !job && !chart;
  useEffect(() => {
    if (!picking) return;
    void refreshProject();
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") void refreshProject();
    }, 3000);
    return () => window.clearInterval(id);
  }, [picking, refreshProject]);

  // The song's position while it plays under the chart.
  useEffect(() => {
    if (!player?.playing) return;
    let alive = true;
    const id = window.setInterval(async () => {
      try {
        const next = await call<PlayerStatus>("stem_player_status");
        if (alive) setPlayer(next);
      } catch {
        /* player busy */
      }
    }, 60);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, [player?.playing]);

  useEffect(
    () => () => {
      if (loadedFile.current) void call("stem_player_control", { action: "pause" }).catch(() => {});
    },
    [],
  );

  const install = useCallback(async () => {
    setInstalling(true);
    try {
      setStatus(await call<FeatureStatus>("chord_ai_install"));
      notify(t("Chords from a song is ready."));
    } catch (e) {
      notify(errorMessage(e), true);
    } finally {
      setInstalling(false);
    }
  }, [notify]);

  const start = useCallback(
    async (path: string) => {
      try {
        if (loadedFile.current) void call("stem_player_control", { action: "pause" }).catch(() => {});
        setPlayer(null);
        const jobId = await call<string>("chord_ai_start", { path });
        setJob({ jobId, stage: "decoding" });
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify],
  );

  const pickAndStart = useCallback(async () => {
    try {
      const path = await call<string | null>("chord_ai_pick_file");
      if (path) await start(path);
    } catch (e) {
      notify(errorMessage(e), true);
    }
  }, [notify, start]);

  const cancel = useCallback(() => {
    if (job) void call("chord_ai_cancel", { jobId: job.jobId }).catch(() => {});
  }, [job]);

  const open = useCallback(
    async (file: string) => {
      try {
        if (loadedFile.current) void call("stem_player_control", { action: "pause" }).catch(() => {});
        setPlayer(null);
        loadedFile.current = null;
        setChart(await call<Chart>("chord_ai_open", { file }));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [notify],
  );

  const remove = useCallback(
    async (file: string) => {
      try {
        await call("chord_ai_delete", { file });
        if (chart?.file === file) setChart(null);
        await refreshHistory();
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [chart, notify, refreshHistory],
  );

  const save = useCallback(
    async (chords: ChordSpan[]) => {
      if (!chart) return;
      setChart({ ...chart, edited: true, transcript: { ...chart.transcript, chords } });
      try {
        setChart(await call<Chart>("chord_ai_save", { file: chart.file, chords }));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [chart, notify],
  );

  /** Decode the chart again, held to another key. */
  const rekey = useCallback(
    async (tonic: number, minor: boolean) => {
      if (!chart) return;
      setRekeying(true);
      try {
        setChart(await call<Chart>("chord_ai_rekey", { file: chart.file, key: { tonic, minor } }));
      } catch (e) {
        notify(errorMessage(e), true);
      } finally {
        setRekeying(false);
      }
    },
    [chart, notify],
  );

  /** Play/pause the song; `at` (seconds) seeks first. */
  const play = useCallback(
    async (at?: number) => {
      if (!chart) return;
      try {
        if (loadedFile.current !== chart.file) {
          await call<PlayerStatus>("chord_ai_play", { file: chart.file });
          loadedFile.current = chart.file;
        }
        if (at != null) await call("stem_player_control", { action: "seek", value: at });
        const action = at != null ? "play" : "toggle";
        setPlayer(await call<PlayerStatus>("stem_player_control", { action, value: null }));
      } catch (e) {
        notify(errorMessage(e), true);
      }
    },
    [chart, notify],
  );

  const pause = useCallback(async () => {
    try {
      setPlayer(await call<PlayerStatus>("stem_player_control", { action: "pause", value: null }));
    } catch {
      /* nothing playing */
    }
  }, []);

  const putInFl = useCallback(
    async (chords: KnownChord[], bass: boolean, tempo: number | null, played: { notes: FlNote[]; bass_notes: FlNote[] } | null = null) => {
      if (!chart) return;
      setSending(true);
      try {
        const reply = await call<ImportReply>("fl_link_import", {
          request: { name: chart.title, chords, bass, bass_channel: null, tempo, notes: played?.notes ?? [], bass_notes: played?.bass_notes ?? [] },
        });
        if (reply.ok) {
          const where = [reply.channel, reply.bass_channel].filter(Boolean).join(" + ");
          notify(`${t("Put in FL")}: ${reply.pattern_name ?? ""}${where ? ` (${where})` : ""}`);
        } else notify(reply.message || t("FL Studio did not take the chords."), true);
      } catch (e) {
        notify(errorMessage(e), true);
      } finally {
        setSending(false);
      }
    },
    [chart, notify],
  );

  return {
    status,
    installing,
    transfers,
    job,
    chart,
    history,
    player,
    sending,
    project,
    rekeying,
    refreshProject,
    rekey,
    install,
    start,
    pickAndStart,
    cancel,
    open,
    remove,
    save,
    play,
    pause,
    putInFl,
    close: () => setChart(null),
  };
}
