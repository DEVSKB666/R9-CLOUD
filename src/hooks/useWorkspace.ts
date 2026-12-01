import { parseSmartQuery } from "../lib/search/smartQuery";
import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { call, errorMessage, isUiPreview } from "../lib/api";
import { applyPreferences, t } from "../lib/i18n";
import { retryCovers } from "../components/ui/Waveform";
import { controlPlayback, getPlayback, beginPlaybackSelection, failPlaybackSelection } from "./playback";
import type {
  Sample,
  Query,
  Stats,
  SearchResult,
  Page,
  Session,
  Notice,
  Settings,
} from "../lib/types";
export interface Pack {
  id: string;
  name: string;
  color: string;
  count: number;
  genre: string;
  coverAssetId?: string | null;
  folders: string[];
}
export interface Notification {
  id: string;
  title: string;
  body: string;
  createdAt: number;
  read: boolean;
}
const displayPackName = (name: string) => name.replace(/\s+/g," ").trim();
const emptyStats: Stats = {
  samples: 0,
  favorites: 0,
  packs: 0,
  totalBytes: 0,
  vaultBytes: 0,
  cacheBytes: 0,
  freeBytes: 0,
  vaultPath: "",
  demoSamples: 0,
};
const emptySession: Session = {
  authenticated: false,
  isOwner: false,
  role: "guest",
  credits: 0,
};
type CatalogConnection = "online" | "offline" | "unavailable";
export function useWorkspace() {
  const [preferences, setPreferences] = useState<Settings | null>(null),
    [page, setPage] = useState<Page>(() => (isUiPreview && (new URLSearchParams(location.search).get("page") as Page)) || "library"),
    [search, setSearch] = useState(""),
    [query, setQuery] = useState<Query>({ text: "", offset: 0, limit: 100 }),
    [pack, setPack] = useState<string>(),
    [samples, setSamples] = useState<Sample[]>([]),
    [packs, setPacks] = useState<Pack[]>([]),
    [total, setTotal] = useState(0),
    [stats, setStats] = useState(emptyStats),
    [selected, setSelected] = useState<Sample | null>(null),
    [session, setSession] = useState(emptySession),
    [notice, setNotice] = useState<Notice | null>(null),
    [loading, setLoading] = useState(true),
    [busy, setBusy] = useState(""),
    [error, setError] = useState(""),
    [notifications, setNotifications] = useState<Notification[]>([]),
    [syncing, setSyncing] = useState(false),
    [connection, setConnection] = useState<CatalogConnection | "local">(
      "local",
    );
  const request = useRef(0),
    playRequest = useRef(0),
    searchContext = useRef(""),
    selection = useRef(selected),
    tracks = useRef(new Map<string, Sample>()),
    mounted = useRef(true);
  selection.current = selected;
  const lastConnectionAlert = useRef<CatalogConnection | null>(null);
  const notify = useCallback(
    (message: string, error = false) =>
      setNotice({ message: t(message), error }),
    [],
  );
  const fail = useCallback(
    (e: unknown) => notify(errorMessage(e), true),
    [notify],
  );
  const refreshSession = useCallback(async () => {
    try {
      setSession(await call<Session>("get_session"));
      retryCovers();
    } catch {
      setSession(emptySession);
    }
  }, []);
  const refreshStats = useCallback(async () => {
    try {
      const [s, p] = await Promise.all([
        call<Stats>("library_stats"),
        call<Pack[]>("list_packs"),
      ]);
      setStats(s);
      setPacks(
        p.map((pack) => ({ ...pack, name: displayPackName(pack.name) })),
      );
    } catch (e) {
      fail(e);
    }
  }, [fail]);
  const loadNotifications = useCallback(async (markRead = false) => {
    try {
      setNotifications(
        await call<Notification[]>("notifications", { markRead }),
      );
    } catch {}
  }, []);
  const refresh = useCallback(async () => {
    const n = ++request.current;
    const context = JSON.stringify([
      query,
      search,
      pack,
      page,
      preferences?.showDemoSounds,
    ]);
    if (searchContext.current !== context) {
      setLoading(true);
      searchContext.current = context;
    }
    setError("");
    try {
      // "dark 808 140 bpm F minor" → text "dark 808" + tempo/key filters.
      // Explicit filter choices always win over what was parsed from the text.
      const smart = parseSmartQuery(search);
      const r = await call<SearchResult>("library_search", {
        query: {
          ...smart.filters,
          ...Object.fromEntries(Object.entries(query).filter(([, v]) => v !== undefined)),
          // Typed words ("808") and chosen chips both narrow the list.
          types: [...new Set([...(smart.filters.types ?? []), ...(query.types ?? [])])],
          text: smart.text,
          pack,
          hideDemo: preferences?.showDemoSounds === false,
          favorites: page === "favorites",
        },
      });
      if (n !== request.current || !mounted.current) return;
      r.samples = r.samples.map((sample) => ({
        ...sample,
        pack: displayPackName(sample.pack),
      }));
      setSamples(r.samples);
      setTotal(r.total);
      r.samples.forEach((s) => tracks.current.set(s.id, s));
      for (const id of tracks.current.keys()) {
        if (tracks.current.size <= 300) break;
        if (id !== selection.current?.id && id !== getPlayback().sampleId)
          tracks.current.delete(id);
      }
      const updated =
        selection.current &&
        r.samples.find((s) => s.id === selection.current?.id);
      if (updated) setSelected(updated);
    } catch (e) {
      if (n === request.current && mounted.current) setError(errorMessage(e));
    } finally {
      if (n === request.current && mounted.current) setLoading(false);
    }
  }, [query, search, pack, page, preferences?.showDemoSounds]);
  const refreshAll = useCallback(async () => {
    await Promise.all([refresh(), refreshStats()]);
  }, [refresh, refreshStats]);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      request.current++;
    };
  }, []);
  useEffect(() => {
    const change = (e: Event) =>
      setPreferences((e as CustomEvent<Settings>).detail);
    window.addEventListener("samplevault-preferences", change);
    void call<Settings>("get_settings").then(applyPreferences).catch(fail);
    return () => window.removeEventListener("samplevault-preferences", change);
  }, [fail]);
  useEffect(() => {
    const timer = setTimeout(() => void refresh(), search ? 160 : 0);
    return () => clearTimeout(timer);
  }, [refresh, search]);
  useEffect(() => {
    void refreshStats();
    void refreshSession();
    void loadNotifications();
  }, [refreshStats, refreshSession, loadNotifications]);
  useEffect(() => {
    if (!isTauri()) return;
    let refreshTimer: ReturnType<typeof setTimeout> | undefined;
    let refreshing = false, dirty = false, disposed = false;
    const flush = async () => {
      if (disposed) return;
      if (refreshing) { dirty = true; return; }
      refreshing = true;
      try { await refreshAll(); } finally {
        refreshing = false;
        if (dirty && !disposed) { dirty = false; refreshTimer = setTimeout(() => void flush(), 300); }
      }
    };
    const a = listen("library-changed", () => {
      clearTimeout(refreshTimer);
      refreshTimer = setTimeout(() => void flush(), 300);
    });
    const b = listen("cloud-notification", () => {
      void loadNotifications();
    });
    const c = listen<{ status: CatalogConnection }>("catalog-status", ({ payload: { status } }) => {
      const previous = lastConnectionAlert.current;
      if (previous !== status) {
        if (status === "offline") {
          notify("Server connection lost. R9-CLOUD will retry automatically.", true);
        } else if (status === "unavailable") {
          notify("The cloud library is temporarily unavailable. Your local library is still available.", true);
        } else if (previous) {
          notify("Cloud library connection restored.");
          void refreshSession();
        }
        lastConnectionAlert.current = status;
      }
      setConnection(status);
    });
    return () => {
      disposed = true;
      clearTimeout(refreshTimer);
      dirty = false;
      void a.then((f) => f());
      void b.then((f) => f());
      void c.then((f) => f());
    };
  }, [refreshAll, loadNotifications, notify, refreshSession]);
  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(
      () => setNotice(null),
      notice.error ? 10000 : 5000,
    );
    return () => clearTimeout(timer);
  }, [notice]);
  const play = useCallback(
    async (sample: Sample) => {
      const playId = ++playRequest.current;
      setSelected(sample);
      tracks.current.set(sample.id, sample);
      setBusy(sample.id);
      const requestId = beginPlaybackSelection(sample.id);
      try {
        await call(sample.source === "cloud" ? "listen_full" : "play_sample", { id: sample.id, requestId });
      } catch {
        if (playId === playRequest.current) {
          failPlaybackSelection(sample.id, requestId);
        }
      } finally {
        if (playId === playRequest.current) setBusy("");
      }
    },
    [],
  );
  const toggle = useCallback(
    async (sample: Sample) => {
      const current = getPlayback();
      if (current.sampleId === sample.id && current.state !== "ended" && current.state !== "error") {
        try {
          await controlPlayback("toggle");
        } catch (e) {
          fail(e);
        }
      } else await play(sample);
    },
    [play, fail],
  );
  const favorite = useCallback(
    async (sample: Sample) => {
      try {
        const favorite = await call<boolean>("toggle_favorite", {
          id: sample.id,
        });
        const updated = { ...sample, favorite };
        tracks.current.set(sample.id, updated);
        setSamples((v) => v.map((s) => (s.id === sample.id ? updated : s)));
        setSelected((v) => (v?.id === sample.id ? updated : v));
        // The sidebar badge updates at once; the exact count follows from the library.
        if (favorite !== sample.favorite)
          setStats((st) => ({ ...st, favorites: Math.max(0, (st.favorites ?? 0) + (favorite ? 1 : -1)) }));
        void refreshStats();
      } catch (e) {
        fail(e);
      }
    },
    [fail, refreshStats],
  );
  const sync = useCallback(async () => {
    setSyncing(true);
    try {
      await call("refresh_catalog");
      setConnection("online");
      await refreshAll();
      retryCovers();
      notify("Library is up to date.");
    } catch (e) {
      fail(e);
    } finally {
      setSyncing(false);
    }
  }, [refreshAll, notify, fail]);
  const navigate = useCallback((next: Page) => {
    setPage(next);
    setPack(undefined);
    setSearch("");
    setQuery({ text: "", offset: 0, limit: 100 });
  }, []);
  const openPack = useCallback((id: string) => {
    setPage("library");
    setPack(id);
    setSearch("");
    setQuery({ text: "", offset: 0, limit: 100 });
  }, []);
  const searchFor = useCallback((value: string) => {
    setSearch(value);
    setQuery((q) => ({ ...q, offset: 0 }));
    setPage((page) => (page === "presets" || page === "midi" ? page : "library"));
  }, []);
  const setPackView = useCallback((view: "library" | "midi" | "presets") => {
    setPage(view);
    setSearch("");
    setQuery({ text: "", offset: 0, limit: 100 });
  }, []);
  const getSample = useCallback((id: string) => tracks.current.get(id), []);
  const choose = useCallback(
    (sample: Sample) => {
      setSelected(sample);
      if (preferences?.autoplay) void play(sample);
    },
    [preferences?.autoplay, play],
  );
  const reset = useCallback(() => {
    setSearch("");
    setPack(undefined);
    setQuery({ text: "", offset: 0, limit: 100 });
  }, []);
  return {
    preferences,
    page,
    search,
    query,
    setQuery,
    pack,
    setPack,
    samples,
    packs,
    total,
    stats,
    selected,
    setSelected,
    session,
    notice,
    setNotice,
    loading,
    busy,
    error,
    notifications,
    syncing,
    connection,
    notify,
    fail,
    refreshSession,
    refreshStats,
    refresh,
    refreshAll,
    loadNotifications,
    play,
    toggle,
    favorite,
    sync,
    navigate,
    openPack,
    setPackView,
    searchFor,
    getSample,
    choose,
    reset,
  };
}
export type Workspace = ReturnType<typeof useWorkspace>;
