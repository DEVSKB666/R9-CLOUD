import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { bytes, call, errorMessage } from "../lib/api";
import { t } from "../lib/i18n";
import type { Session, Settings, Stats } from "../lib/types";
import type { FeatureStatus } from "../pages/stems/useStems";
import type { LinkStatus } from "../pages/chords/useFlLink";
import type { Transfer } from "../hooks/useDelivery";

/** Version the readiness check last ran for; it runs again after an update. */
const READY_KEY = "r9.readyVersion";
/** Less than this on the library drive and saving originals soon fails. */
/** The default free space kept on the library's drive (Settings can change it). */
export const MIN_FREE_BYTES = 2 * 1024 ** 3;

export function needsReadiness() {
  if (!isTauri()) return false;
  try {
    return localStorage.getItem(READY_KEY) !== __APP_VERSION__;
  } catch {
    return false;
  }
}
export function markReady() {
  try {
    localStorage.setItem(READY_KEY, __APP_VERSION__);
  } catch {
    /* storage unavailable: the check simply shows again next launch */
  }
}

export type Server = "ok" | "degraded" | "offline";
export type ItemId = "account" | "storage" | "server" | "stems" | "chords" | "fl" | "cache";
export type ItemState = "checking" | "ready" | "attention" | "optional" | "unsupported" | "working";
export type Action = { label: string; run: () => void; primary?: boolean };
export interface Item {
  id: ItemId;
  title: string;
  detail: string;
  state: ItemState;
  /** 0–1 while a download runs; null when its size is not known yet. */
  progress?: number | null;
  actions: Action[];
}

export interface Facts {
  session?: Session | null;
  settings?: Settings | null;
  stats?: Stats | null;
  server?: Server;
  stems?: FeatureStatus | null;
  chords?: FeatureStatus | null;
  fl?: LinkStatus | null;
}
export interface Handlers {
  signIn: () => void;
  chooseFolder: () => void;
  retryServer: () => void;
  installStems: () => void;
  installChords: () => void;
  installFl: () => void;
  setupFl: () => void;
  openLink: (name: "loopmidi") => void;
  recheckFl: () => void;
}
type Work = Partial<Record<ItemId, { progress: number | null } | undefined>>;
type Errors = Partial<Record<ItemId, string>>;

/** What each part of the app needs, from what the checks found. Pure, so it is tested directly. */
export function readinessItems(f: Facts, on: Handlers, work: Work = {}, errors: Errors = {}): Item[] {
  const busy = (id: ItemId) => work[id];
  const withError = (id: ItemId, detail: string) => (errors[id] ? `${t("Could not finish")}: ${errors[id]}` : detail);
  const items: Item[] = [];

  items.push(
    f.session === undefined
      ? { id: "account", title: t("Account"), detail: t("Checking…"), state: "checking", actions: [] }
      : f.session?.authenticated
        ? { id: "account", title: t("Account"), detail: f.session.email ? `${t("Signed in as")} ${f.session.email}` : t("Signed in"), state: "ready", actions: [] }
        : {
            id: "account",
            title: t("Account"),
            detail: withError("account", t("Sign in to play and download sounds from the cloud library.")),
            state: busy("account") ? "working" : "attention",
            actions: busy("account") ? [] : [{ label: t("Sign in with Google"), run: on.signIn, primary: true }],
          },
  );

  if (f.stats === undefined) items.push({ id: "storage", title: t("Library folder"), detail: t("Checking…"), state: "checking", actions: [] });
  else {
    // The same reserve the app keeps when it saves sounds (Settings → Storage).
    const keepGb = f.settings?.minFreeGb ?? MIN_FREE_BYTES / 1024 ** 3;
    const low = !!f.stats && f.stats.freeBytes < keepGb * 1024 ** 3;
    items.push({
      id: "storage",
      title: t("Library folder"),
      detail: !f.stats
        ? t("The library could not be read. Choose a folder to keep sounds in.")
        : low
          ? t("Only {free} free on this drive. Keep at least {keep} GB free or choose another drive.").replace("{free}", bytes(f.stats.freeBytes)).replace("{keep}", String(keepGb))
          : `${bytes(f.stats.freeBytes)} ${t("free in")} ${f.stats.vaultPath}`,
      state: !f.stats || low ? "attention" : "ready",
      actions: [{ label: t("Choose folder"), run: on.chooseFolder }],
    });
  }

  items.push(
    f.server === undefined
      ? { id: "server", title: t("R9 CLOUD server"), detail: t("Checking…"), state: "checking", actions: [] }
      : f.server === "ok"
        ? { id: "server", title: t("R9 CLOUD server"), detail: t("Connected."), state: "ready", actions: [] }
        : {
            id: "server",
            title: t("R9 CLOUD server"),
            detail: t(f.server === "degraded" ? "Connected, but some cloud services are down right now." : "Not reachable. Sounds you already have still work."),
            state: "attention",
            actions: [{ label: t("Try again"), run: on.retryServer }],
          },
  );

  const progressOf = (id: ItemId) => busy(id)?.progress;
  if (f.stems === undefined) items.push({ id: "stems", title: t("Stem separation model"), detail: t("Checking…"), state: "checking", actions: [] });
  else if (!f.stems?.supported)
    items.push({ id: "stems", title: t("Stem separation model"), detail: t("Not available on this computer."), state: "unsupported", actions: [] });
  else if (f.stems.installed) items.push({ id: "stems", title: t("Stem separation model"), detail: t("Installed. Split any song into vocals, drums, bass and more."), state: "ready", actions: [] });
  else
    items.push({
      id: "stems",
      title: t("Stem separation model"),
      detail: withError("stems", busy("stems") ? t("Downloading the model…") : t("Optional. Splits a song into vocals, drums, bass and more, on this computer.")),
      state: busy("stems") ? "working" : "optional",
      progress: progressOf("stems"),
      actions: busy("stems") ? [] : [{ label: t("Download"), run: on.installStems }],
    });

  if (f.chords === undefined) items.push({ id: "chords", title: t("Chords from a song"), detail: t("Checking…"), state: "checking", actions: [] });
  else if (!f.chords?.supported)
    items.push({ id: "chords", title: t("Chords from a song"), detail: t("Not available on this computer."), state: "unsupported", actions: [] });
  else if (f.chords.installed) items.push({ id: "chords", title: t("Chords from a song"), detail: t("Installed. Find the chords of any song."), state: "ready", actions: [] });
  else
    items.push({
      id: "chords",
      title: t("Chords from a song"),
      detail: withError(
        "chords",
        busy("chords")
          ? t("Downloading the model…")
          : f.stems?.installed
            ? t("Optional. Finds the chords of a song, on this computer.")
            : t("Optional. Finds the chords of a song; the stem separation model downloads with it."),
      ),
      state: busy("chords") ? "working" : "optional",
      progress: progressOf("chords"),
      actions: busy("chords") ? [] : [{ label: t("Download"), run: on.installChords }],
    });

  if (f.fl === undefined) items.push({ id: "fl", title: t("FL Studio link"), detail: t("Checking…"), state: "checking", actions: [] });
  else if (!f.fl)
    items.push({ id: "fl", title: t("FL Studio link"), detail: withError("fl", t("Could not check FL Studio.")), state: "optional", actions: [{ label: t("Check again"), run: on.recheckFl }] });
  else if (!f.fl.flFound)
    items.push({
      id: "fl",
      title: t("FL Studio link"),
      detail: t("FL Studio was not found. Open FL Studio once on this computer, then check again."),
      state: "optional",
      actions: [{ label: t("Check again"), run: on.recheckFl }],
    });
  else if (!f.fl.scriptUpToDate)
    items.push({
      id: "fl",
      title: t("FL Studio link"),
      detail: withError("fl", t(f.fl.scriptInstalled ? "A newer FL Studio script is ready to install." : "Install the script that lets R9 CLOUD write chords into FL Studio.")),
      state: busy("fl") ? "working" : "attention",
      actions: busy("fl") ? [] : [{ label: t("Install script"), run: on.installFl, primary: true }],
    });
  else if (f.fl.needsLoopMidi)
    items.push({
      id: "fl",
      title: t("FL Studio link"),
      detail: busy("fl")
        ? t("Setting up the FL Studio link. Windows may ask once for permission to install loopMIDI.")
        : withError("fl", t("R9 CLOUD installs loopMIDI, adds its ports and sets up FL Studio for you. Close FL Studio first.")),
      state: busy("fl") ? "working" : "attention",
      actions: busy("fl")
        ? []
        : [
            { label: t("Set up automatically"), run: on.setupFl, primary: true },
            { label: t("Get loopMIDI"), run: () => on.openLink("loopmidi") },
          ],
    });
  else items.push({ id: "fl", title: t("FL Studio link"), detail: t("Ready. FL Studio picks up the R9 Chords port by itself."), state: "ready", actions: [] });

  if (f.settings === undefined || f.stats === undefined)
    items.push({ id: "cache", title: t("Preview cache"), detail: t("Checking…"), state: "checking", actions: [] });
  else
    items.push({
      id: "cache",
      title: t("Preview cache"),
      detail: f.settings
        ? `${t("Using")} ${bytes(f.stats?.cacheBytes ?? 0)} ${t("of")} ${f.settings.cacheLimitGb} GB. ${t("Sounds you hear play instantly next time.")}`
        : t("Uses the default size. Change it in Settings."),
      state: "ready",
      actions: [],
    });
  return items;
}

const withTimeout = <T,>(p: Promise<T>, ms: number) =>
  Promise.race([p, new Promise<never>((_, reject) => setTimeout(() => reject(new Error("timeout")), ms))]);

/** Runs the checks, the installs and their progress. */
export function useReadiness() {
  const [facts, setFacts] = useState<Facts>({});
  const [work, setWork] = useState<Work>({});
  const [errors, setErrors] = useState<Errors>({});
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const patch = useCallback((p: Facts) => {
    if (alive.current) setFacts((f) => ({ ...f, ...p }));
  }, []);

  const checkServer = useCallback(() => {
    patch({ server: undefined });
    const ask = () => withTimeout(call<{ serviceStatus?: string }>("remote_request", { method: "GET", path: "/v1/desktop-status", body: null }), 8000);
    // One more try before saying "not reachable": a single dropped request
    // (Wi-Fi waking up, a busy start) is not an outage.
    void ask()
      .catch(() => new Promise((r) => setTimeout(r, 1500)).then(ask))
      .then((s) => patch({ server: s?.serviceStatus === "degraded" ? "degraded" : "ok" }))
      .catch(() => patch({ server: "offline" }));
  }, [patch]);
  const checkFl = useCallback(() => {
    patch({ fl: undefined });
    void call<LinkStatus>("fl_link_status").then((fl) => patch({ fl })).catch(() => patch({ fl: null }));
  }, [patch]);
  const refresh = useCallback(() => {
    if (!isTauri()) return;
    void call<Session>("get_session").then((session) => patch({ session })).catch(() => patch({ session: null }));
    void call<Settings>("get_settings").then((settings) => patch({ settings })).catch(() => patch({ settings: null }));
    void call<Stats>("library_stats").then((stats) => patch({ stats })).catch(() => patch({ stats: null }));
    void call<FeatureStatus>("stems_status").then((stems) => patch({ stems })).catch(() => patch({ stems: null }));
    void call<FeatureStatus>("chord_ai_status").then((chords) => patch({ chords })).catch(() => patch({ chords: null }));
    checkServer();
    checkFl();
  }, [patch, checkServer, checkFl]);
  useEffect(refresh, [refresh]);

  // Model downloads report through transfer-progress.
  useEffect(() => {
    if (!isTauri()) return;
    let stop: (() => void) | undefined;
    let cancelled = false;
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen<Transfer>("transfer-progress", ({ payload }) => {
        const id: ItemId | null = payload.id.startsWith("stems-") ? "stems" : payload.id === "chords-model" ? "chords" : null;
        if (!id) return;
        const progress = payload.total ? Math.min(1, (payload.received ?? 0) / payload.total) : null;
        setWork((w) => (w[id] ? { ...w, [id]: { progress } } : w));
      }).then((f) => (cancelled ? f() : (stop = f))),
    );
    return () => {
      cancelled = true;
      stop?.();
    };
  }, []);

  const task = useCallback(
    (id: ItemId, job: () => Promise<void>) => {
      if (work[id]) return;
      setWork((w) => ({ ...w, [id]: { progress: null } }));
      setErrors((e) => ({ ...e, [id]: undefined }));
      void job()
        .catch((e) => alive.current && setErrors((x) => ({ ...x, [id]: t(errorMessage(e)) })))
        .finally(() => alive.current && setWork((w) => ({ ...w, [id]: undefined })));
    },
    [work],
  );

  const handlers: Handlers = {
    signIn: () =>
      task("account", async () => {
        await call("sign_in_google");
        patch({ session: await call<Session>("get_session") });
      }),
    chooseFolder: () => {
      void call<string | null>("choose_vault_folder")
        .then(async (chosen) => {
          if (chosen) patch({ stats: await call<Stats>("library_stats") });
        })
        .catch((e) => setErrors((x) => ({ ...x, storage: t(errorMessage(e)) })));
    },
    retryServer: checkServer,
    installStems: () => task("stems", async () => patch({ stems: await call<FeatureStatus>("stems_install") })),
    installChords: () =>
      task("chords", async () => {
        if (!facts.stems?.installed) patch({ stems: await call<FeatureStatus>("stems_install") });
        patch({ chords: await call<FeatureStatus>("chord_ai_install") });
      }),
    installFl: () => task("fl", async () => patch({ fl: await call<LinkStatus>("fl_link_install") })),
    setupFl: () => task("fl", async () => patch({ fl: await call<LinkStatus>("fl_link_setup") })),
    openLink: (name) => void call("open_help_link", { name }).catch(() => {}),
    recheckFl: checkFl,
  };
  const items = readinessItems(facts, handlers, work, errors);
  return { items, refresh, busy: Object.values(work).some(Boolean) };
}
