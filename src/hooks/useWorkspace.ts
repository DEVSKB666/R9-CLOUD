import { parseSmartQuery } from "../lib/search/smartQuery";
import { useCallback, useEffect, useRef, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useDesktopStatus } from "./useDesktopStatus";
import { call, errorMessage, isUiPreview } from "../lib/api";
import { applyPreferences, t } from "../lib/i18n";
import { packToast, toast } from "../lib/toast";
import { retryCovers } from "../components/ui/Waveform";
import { controlPlayback, getPlayback, beginPlaybackSelection, failPlaybackSelection } from "./playback";
import type {
  Sample,
  Query,
  Stats,
  SearchResult,
  Page,
  Session,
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
interface ArrivedPackEvent {
  pack: string;
  packId: string;
  count: number;
  newPack: boolean;
  coverAssetId?: string | null;
}

export interface Notification {
  id: string;
  title: string;
  body: string;
  /** The pack it is about (empty for library-wide news). */
  pack?: string;
  createdAt: number;
  read: boolean;
  kind?: "announcement" | "maintenance" | "update";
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
/** Rows per library request; the library returns at most this many at once. */
const PAGE = 100;
const MAX_PAGE = 500;
const emptySession: Session = {
  authenticated: false,
  isOwner: false,
  role: "guest",
  credits: 0,
};
import { isOnThisComputer, requireAccount, setSignedIn } from "../lib/account";
import { connectionAlerts, type CatalogConnection } from "../lib/connectionAlerts";
export function useWorkspace() {
  const { maintenance, supportEmail, serviceStatus, aiChat, aiWeb, aiImages, announcements, markAnnouncementsRead } = useDesktopStatus();
  const openPackRef = useRef<(id: string) => void>(() => {});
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
    [loading, setLoading] = useState(true),
    [loadingMore, setLoadingMore] = useState(false),
    [moreFailed, setMoreFailed] = useState(false),
    [busy, setBusy] = useState(""),
    [error, setError] = useState(""),
    [notifications, setNotifications] = useState<Notification[]>([]),
    [catalogRevision, setCatalogRevision] = useState(0),
    [syncing, setSyncing] = useState(false),
    [syncProgress, setSyncProgress] = useState<{ done: number; total: number | null } | null>(() => (isUiPreview && new URLSearchParams(location.search).has("syncing") ? { done: 15905, total: 34939 } : null)),
    [connection, setConnection] = useState<CatalogConnection | "local">(
      "local",
    );
  const request = useRef(0),
    playRequest = useRef(0),
    searchContext = useRef(""),
    rows = useRef<Sample[]>([]),
    growing = useRef(0),
    selection = useRef(selected),
    tracks = useRef(new Map<string, Sample>()),
    mounted = useRef(true);
  selection.current = selected;
  rows.current = samples;
  // Fetch the selected sound's original ahead of a drag (into the library's
  // transfer folder), so dragging it into a DAW starts at once instead of
  // needing a second try while the download runs.
  const warmId = selected?.source === "cloud" && !selected.localAvailable ? selected.id : "";
  useEffect(() => {
    if (!warmId || !session.authenticated || !isTauri()) return;
    const timer = setTimeout(() => void call("warm_sample", { id: warmId }).catch(() => {}), 600);
    return () => clearTimeout(timer);
  }, [warmId, session.authenticated]);
  const notify = useCallback(
    (message: string, error = false) =>
      void toast(t(message), error ? "error" : "success"),
    [],
  );
  const fail = useCallback(
    (e: unknown) => notify(errorMessage(e), true),
    [notify],
  );
  const refreshSession = useCallback(async () => {
    try {
      const next = await call<Session>("get_session");
      setSignedIn(next.authenticated);
      setSession(next);
      retryCovers();
    } catch {
      setSignedIn(null);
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
    if (markRead) markAnnouncementsRead();
    try {
      setNotifications(
        await call<Notification[]>("notifications", { markRead }),
      );
    } catch {}
  }, [markAnnouncementsRead]);
  // What the list shows: filters, search, pack and page, without the paging.
  const listKey = JSON.stringify([
    { ...query, offset: 0, limit: 0 },
    search,
    pack,
    page,
    preferences?.showDemoSounds,
  ]);
  const fetchRows = useCallback(
    async (offset: number, limit: number): Promise<SearchResult> => {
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
          offset,
          limit,
        },
      });
      return { ...r, samples: r.samples.map((sample) => ({ ...sample, pack: displayPackName(sample.pack) })) };
    },
    // `listKey` covers every value read above; object identity alone never refetches.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [listKey],
  );
  const remember = useCallback((list: Sample[]) => {
    list.forEach((s) => tracks.current.set(s.id, s));
    for (const id of tracks.current.keys()) {
      if (tracks.current.size <= 300) break;
      if (id !== selection.current?.id && id !== getPlayback().sampleId)
        tracks.current.delete(id);
    }
  }, []);
  const refresh = useCallback(async () => {
    const n = ++request.current;
    // A new list starts at the first page. The same list (the library changed)
    // is read again as far as it was open, so the view keeps its place.
    let wanted = Math.max(PAGE, rows.current.length);
    if (searchContext.current !== listKey) {
      setLoading(true);
      searchContext.current = listKey;
      rows.current = [];
      wanted = PAGE;
    }
    setError("");
    setMoreFailed(false);
    try {
      const found = new Map<string, Sample>();
      let read = 0, count = 0;
      do {
        const r = await fetchRows(read, Math.min(MAX_PAGE, wanted - read));
        if (n !== request.current || !mounted.current) return;
        r.samples.forEach((s) => found.set(s.id, s));
        read += r.samples.length;
        count = r.total;
        if (!r.samples.length) break;
      } while (read < wanted && read < count);
      const list = [...found.values()];
      rows.current = list;
      setSamples(list);
      setTotal(count);
      remember(list);
      const updated = selection.current && found.get(selection.current.id);
      if (updated) setSelected(updated);
    } catch (e) {
      if (n === request.current && mounted.current) {
        searchContext.current = "";
        setError(errorMessage(e));
      }
    } finally {
      if (n === request.current && mounted.current) setLoading(false);
    }
  }, [listKey, fetchRows, remember]);
  const refreshAll = useCallback(async () => {
    await Promise.all([refresh(), refreshStats()]);
  }, [refresh, refreshStats]);
  // Infinite scroll: read only the next page and add it at the end, so earlier
  // rows never refetch or jump. A page that belongs to an older list is dropped.
  const loadMore = useCallback(async () => {
    const n = request.current;
    if (growing.current === n || searchContext.current !== listKey) return;
    growing.current = n;
    setLoadingMore(true);
    setMoreFailed(false);
    try {
      const r = await fetchRows(rows.current.length, PAGE);
      if (n !== request.current || !mounted.current) return;
      const known = new Set(rows.current.map((s) => s.id));
      const added = r.samples.filter((s) => !known.has(s.id));
      const list = [...rows.current, ...added];
      rows.current = list;
      setSamples(list);
      // Nothing new although more was promised: the library changed meanwhile.
      // End here; its own change event reads the list again.
      setTotal(added.length ? r.total : list.length);
      remember(added);
    } catch {
      if (n === request.current && mounted.current) setMoreFailed(true);
    } finally {
      if (growing.current === n) {
        growing.current = 0;
        if (mounted.current) setLoadingMore(false);
      }
    }
  }, [listKey, fetchRows, remember]);
  const refreshAllRef = useRef(refreshAll);
  refreshAllRef.current = refreshAll;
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
    window.addEventListener("r9-preferences", change);
    void call<Settings>("get_settings").then(applyPreferences).catch(fail);
    return () => window.removeEventListener("r9-preferences", change);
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
      try {
        await refreshAllRef.current();
        if (!disposed) setCatalogRevision((revision) => revision + 1);
      } finally {
        refreshing = false;
        if (dirty && !disposed) { dirty = false; refreshTimer = setTimeout(() => void flush(), 300); }
      }
    };
    const a = listen("library-changed", () => {
      retryCovers(); // covers that failed may be there now
      clearTimeout(refreshTimer);
      refreshTimer = setTimeout(() => void flush(), 300);
    });
    const b = listen("cloud-notification", () => {
      void loadNotifications();
    });
    const alerts = connectionAlerts({
      lost: (status) =>
        status === "offline"
          ? notify("Server connection lost. R9-CLOUD will retry automatically.", true)
          : notify("The cloud library is temporarily unavailable. Your local library is still available.", true),
      restored: () => {
        notify("Cloud library connection restored.");
        void refreshSession();
      },
      status: setConnection,
    });
    const c = listen<{ status: CatalogConnection }>("catalog-status", ({ payload: { status } }) => alerts.update(status));
    // Packs that just arrived: a card each (the newest three), the rest counted.
    const d = listen<ArrivedPackEvent[]>("packs-arrived", ({ payload }) => {
      const shown = [...payload].sort((x, y) => Number(y.newPack) - Number(x.newPack) || y.count - x.count);
      for (const p of shown.slice(0, 3))
        packToast({
          name: p.pack,
          count: p.count,
          newPack: p.newPack,
          coverAssetId: p.coverAssetId,
          open: () => openPackRef.current(p.packId || p.pack),
        });
      if (shown.length > 3) toast(`${t("And")} ${shown.length - 3} ${t("more packs")}`, "info");
    });
    const progress = listen<{ done: number; total: number | null; active: boolean }>(
      "catalog-progress",
      ({ payload: { active, done, total } }) => setSyncProgress(active ? { done, total } : null),
    );
    return () => {
      void progress.then((f) => f());
      disposed = true;
      clearTimeout(refreshTimer);
      alerts.dispose();
      dirty = false;
      void a.then((f) => f());
      void b.then((f) => f());
      void c.then((f) => f());
      void d.then((f) => f());
    };
  }, [loadNotifications, notify, refreshSession]);
  const play = useCallback(
    async (sample: Sample) => {
      if (maintenance?.enabled && sample.source === "cloud" && !sample.localAvailable) {
        notify(maintenance.message || "Cloud services are temporarily under maintenance.", true);
        return;
      }
      const playId = ++playRequest.current;
      setSelected(sample);
      tracks.current.set(sample.id, sample);
      setBusy(sample.id);
      const requestId = beginPlaybackSelection(sample.id);
      try {
        const cloud = sample.source === "cloud" && !(maintenance?.enabled && sample.localAvailable);
        await call(cloud ? "listen_full" : "play_sample", { id: sample.id, requestId });
      } catch {
        if (playId === playRequest.current) {
          failPlaybackSelection(sample.id, requestId);
        }
      } finally {
        if (playId === playRequest.current) setBusy("");
      }
    },
    [maintenance, notify],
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
  const favoriteRef = useRef<(sample: Sample) => Promise<void>>(async () => {});
  const favorite = useCallback(
    async (sample: Sample): Promise<void> => {
      if (!isOnThisComputer(sample) && !requireAccount(() => void favoriteRef.current(sample))) return;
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
  favoriteRef.current = favorite;
  const sync = useCallback(async (full = false) => {
    setSyncing(true);
    try {
      await call("refresh_catalog", { full });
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
  openPackRef.current = openPack;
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
    loadMore,
    loadingMore,
    moreFailed,
    listKey,
    pack,
    setPack,
    samples,
    packs,
    total,
    stats,
    selected,
    setSelected,
    session,
    loading,
    busy,
    error,
    notifications: notifications.concat(announcements).sort((a, b) => b.createdAt - a.createdAt),
    maintenance,
    supportEmail,
    serviceStatus,
    aiChat,
    aiWeb,
    aiImages,
    catalogRevision,
    syncing,
    syncProgress,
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
