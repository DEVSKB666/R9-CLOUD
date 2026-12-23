import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft,
  Blocks,
  Check,
  CircleDashed,
  Cloud,
  CloudDownload,
  Download,
  FolderOpen,
  Gauge,
  HardDrive,
  ListMusic,
  LoaderCircle,
  Music,
  Pause,
  Play,
  Search,
  SkipBack,
  SkipForward,
  SlidersVertical,
  Volume2,
} from "lucide-react";
import { call, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import { controlPlayback, getPlayback } from "../../hooks/playback";
import { brand } from "../../launch/members";
import "./projects.css";

type Notify = (message: string, error?: boolean) => void;

interface Project {
  id: string;
  title: string;
  category: string;
  coverUrl: string | null;
  dawVersion: string;
  bpm: number | null;
  key: string | null;
  bytes: number;
  sampleCount: number;
  pluginCount: number;
}

interface Asset {
  id: string;
  filename: string;
  folderPath: string;
  instrument: string;
  duration: number | null;
  bpm: number | null;
  key: string | null;
  previewUrl: string | null;
  waveform?: string;
}

interface Plugin {
  pluginKey: string;
  displayName: string;
  /** instrument | effect */
  kind: string;
  /** vst | native | preset */
  source: string;
  iconUrl: string | null;
  assetCount: number;
}

interface Installed {
  key: string;
}

interface Local {
  flInstalled: boolean;
  cached: boolean;
  cacheBytes: number;
}

/** Samples per page from the server. */
const ASSET_PAGE = 100;
type Page<T> = { items: T[]; nextOffset: number | null };

// ---- Formatting --------------------------------------------------------------

const fmtBytes = (n: number): string => {
  if (!n || n <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(4, Math.floor(Math.log(n) / Math.log(1024)));
  return `${(n / 1024 ** i).toFixed(i > 1 ? 1 : 0)} ${units[i]}`;
};
const fmtTime = (s: number | null | undefined): string => {
  if (!s || !Number.isFinite(s)) return "0:00";
  return `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
};
const fmtLength = (s: number | null): string => {
  if (!s) return "—";
  const m = Math.floor(s / 60);
  return `${m}:${(s % 60).toFixed(1).padStart(4, "0")}`;
};
/** "B major" → "B", "F minor" → "Fm" (the way producers write keys in a list). */
const shortKey = (key: string | null): string => (key ? key.replace(/ major$/i, "").replace(/ minor$/i, "m") : "—");
/** "26.1.3.5336" → "26.1". */
const flVersion = (v: string): string => v.split(".").slice(0, 2).join(".");
const initials = (title: string): string => {
  const words = (title || "?").trim().split(/[\s_-]+/).filter(Boolean);
  return ((words[0]?.[0] ?? "?") + (words[1]?.[0] ?? words[0]?.[1] ?? "")).toUpperCase();
};
/** Fold a plugin name to the key shape the scanner uses. */
const slug = (name: string): string =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");

// FL Studio's own icon, read once from the installed app.
let flIconPromise: Promise<string | null> | null = null;
function useFlIcon(): string | null {
  const [icon, setIcon] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    flIconPromise ??= call<string | null>("chords_fl_icon").catch(() => null);
    void flIconPromise.then((v) => live && setIcon(v));
    return () => {
      live = false;
    };
  }, []);
  return icon;
}

function FlMark({ icon, size = 18 }: { icon: string | null; size?: number }) {
  return icon ? (
    <img className="pj-flicon" src={icon} alt="" width={size} height={size} draggable={false} />
  ) : (
    <Music size={size - 2} aria-hidden />
  );
}

/** Peaks from the server's base64 min/max envelope, folded to `count` bars. */
function peaks(data: string | undefined, count: number): number[] {
  if (!data) return [];
  let raw: string;
  try {
    raw = atob(data);
  } catch {
    return [];
  }
  const pairs = Math.floor(raw.length / 2);
  if (!pairs) return [];
  const out: number[] = [];
  for (let b = 0; b < count; b++) {
    const from = Math.floor((b * pairs) / count);
    const to = Math.max(from + 1, Math.floor(((b + 1) * pairs) / count));
    let peak = 0;
    for (let i = from; i < to && i < pairs; i++) {
      const lo = (raw.charCodeAt(i * 2) << 24) >> 24;
      const hi = (raw.charCodeAt(i * 2 + 1) << 24) >> 24;
      peak = Math.max(peak, Math.abs(lo), Math.abs(hi));
    }
    out.push(peak / 127);
  }
  return out;
}

function Wave({
  data,
  bars = 56,
  progress,
  onSeek,
  className = "",
}: {
  data?: string;
  bars?: number;
  progress?: number;
  onSeek?: (fraction: number) => void;
  className?: string;
}) {
  const values = useMemo(() => peaks(data, bars), [data, bars]);
  if (!values.length) return <div className={`pj-wave pj-wave-empty ${className}`} aria-hidden />;
  const played = progress == null ? -1 : Math.floor(progress * values.length);
  return (
    <div
      className={`pj-wave ${onSeek ? "pj-wave-seek" : ""} ${className}`}
      aria-hidden={!onSeek}
      onClick={
        onSeek
          ? (e) => {
              const box = e.currentTarget.getBoundingClientRect();
              onSeek(Math.min(1, Math.max(0, (e.clientX - box.left) / box.width)));
            }
          : undefined
      }
    >
      {values.map((p, i) => (
        <i key={i} className={i <= played ? "on" : ""} style={{ height: `${Math.max(10, Math.round(p * 100))}%` }} />
      ))}
    </div>
  );
}

// ---- Player -------------------------------------------------------------------

/** One <audio> for the page: play a sample, step through the list, seek, volume. */
function usePlayer(list: Asset[], renew: (index: number) => Promise<string | null>) {
  const renewRef = useRef(renew);
  renewRef.current = renew;
  // The sample whose link was renewed last, so a broken file is not retried forever.
  const renewed = useRef<string | null>(null);
  const audio = useRef<HTMLAudioElement | null>(null);
  const listRef = useRef(list);
  listRef.current = list;
  const [current, setCurrent] = useState<number | null>(null);
  const currentRef = useRef<number | null>(null);
  currentRef.current = current;
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [volume, setVolume] = useState(0.9);

  const playAt = useCallback((index: number) => {
    const item = listRef.current[index];
    const a = audio.current;
    if (!a || !item?.previewUrl) return;
    // One sound at a time: the library's own player gives way.
    if (getPlayback().playing) void controlPlayback("toggle").catch(() => {});
    a.src = item.previewUrl;
    setCurrent(index);
    setTime(0);
    void a.play().catch(() => setPlaying(false));
  }, []);

  const step = useCallback(
    (dir: 1 | -1) => {
      const items = listRef.current;
      const from = currentRef.current ?? (dir === 1 ? -1 : items.length);
      for (let i = from + dir; i >= 0 && i < items.length; i += dir) {
        if (items[i]?.previewUrl) return playAt(i);
      }
    },
    [playAt],
  );

  useEffect(() => {
    const a = new Audio();
    audio.current = a;
    a.ontimeupdate = () => setTime(a.currentTime);
    a.onloadedmetadata = () => setDuration(a.duration);
    a.onplay = () => setPlaying(true);
    a.onpause = () => setPlaying(false);
    a.onended = () => step(1);
    a.onplaying = () => { renewed.current = null; };
    a.onerror = () => {
      // Signed links last 15 minutes: get a new one once and go on.
      const index = currentRef.current;
      const item = index == null ? undefined : listRef.current[index];
      if (index == null || !item || renewed.current === item.id) return setPlaying(false);
      renewed.current = item.id;
      void renewRef.current(index).then((url) => {
        if (!url || currentRef.current !== index || audio.current !== a) return;
        a.src = url;
        return a.play();
      }).catch(() => setPlaying(false));
    };
    return () => {
      a.onerror = null;
      a.pause();
      a.src = "";
    };
  }, [step]);

  useEffect(() => {
    if (audio.current) audio.current.volume = volume;
  }, [volume]);

  const toggle = useCallback(
    (index: number) => {
      const a = audio.current;
      if (!a) return;
      if (index === currentRef.current) {
        if (a.paused) void a.play().catch(() => {});
        else a.pause();
      } else playAt(index);
    },
    [playAt],
  );

  const seek = useCallback((fraction: number) => {
    const a = audio.current;
    if (a && Number.isFinite(a.duration)) a.currentTime = fraction * a.duration;
  }, []);

  return { current, playing, time, duration, volume, setVolume, toggle, step, seek };
}

// ---- Grid ----------------------------------------------------------------------

function ProjectCard({ project, onOpen }: { project: Project; onOpen: () => void }) {
  return (
    <button className="pj-card" onClick={onOpen} title={project.title}>
      <span className="pj-cover">
        {project.coverUrl ? (
          <img src={project.coverUrl} alt="" loading="lazy" draggable={false} />
        ) : (
          <span className="pj-cover-ph">
            <img src={brand.mark} alt="" draggable={false} />
            <b>{initials(project.title)}</b>
          </span>
        )}
      </span>
      <span className="pj-card-body">
        <strong className="pj-trunc">{project.title}</strong>
        <span className="pj-card-meta">
          {project.bpm ? <em>{Math.round(project.bpm)} BPM</em> : null}
          {project.key ? <em>{shortKey(project.key)}</em> : null}
          <em>
            {project.sampleCount.toLocaleString()} {t("samples")}
          </em>
          <em>
            {project.pluginCount} {t("plugins")}
          </em>
        </span>
      </span>
    </button>
  );
}

function ProjectGrid({ onOpen, notify }: { onOpen: (id: string) => void; notify: Notify }) {
  const [q, setQ] = useState("");
  const [sort, setSort] = useState("recent");
  const [items, setItems] = useState<Project[]>([]);
  const [nextOffset, setNextOffset] = useState<number | null>(null);
  const [state, setState] = useState<"loading" | "ready" | "error">("loading");

  const load = useCallback(
    async (offset: number, append: boolean) => {
      const params = new URLSearchParams({ sort, offset: String(offset) });
      if (q.trim()) params.set("q", q.trim());
      try {
        if (!append) setState("loading");
        const page = await remote<Page<Project>>("GET", `/v1/projects?${params}`);
        setItems((prev) => (append ? [...prev, ...page.items] : page.items));
        setNextOffset(page.nextOffset);
        setState("ready");
      } catch (e) {
        if (!append) setState("error");
        notify((e as Error)?.message || String(e), true);
      }
    },
    [q, sort, notify],
  );

  useEffect(() => {
    const id = setTimeout(() => void load(0, false), 250);
    return () => clearTimeout(id);
  }, [load]);

  return (
    <section className="page-layout pj-page">
      <header className="pj-head">
        <h1 className="pj-title">{t("Project Library")}</h1>
        <p className="pj-sub">{t("Full FL Studio projects — preview their samples, check plugins, and open them in FL.")}</p>
      </header>

      <div className="pj-toolbar">
        <div className="pj-search">
          <Search size={16} />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("Search projects")} aria-label={t("Search projects")} />
        </div>
        <select className="pj-select" value={sort} onChange={(e) => setSort(e.target.value)} aria-label={t("Sort")}>
          <option value="recent">{t("Newest")}</option>
          <option value="oldest">{t("Oldest")}</option>
          <option value="title">{t("Title")}</option>
          <option value="size">{t("Largest")}</option>
        </select>
      </div>

      {state === "loading" ? (
        <div className="pj-note">
          <LoaderCircle className="spin" size={20} /> {t("Loading…")}
        </div>
      ) : state === "error" ? (
        <div className="pj-note">{t("Could not load projects.")}</div>
      ) : items.length === 0 ? (
        <div className="pj-empty">
          <FolderOpen size={44} />
          <h2>{q.trim() ? t("No projects match your search") : t("No projects yet")}</h2>
          <p>{t("Projects your team publishes show up here.")}</p>
        </div>
      ) : (
        <>
          <div className="pj-grid">
            {items.map((p) => (
              <ProjectCard key={p.id} project={p} onOpen={() => onOpen(p.id)} />
            ))}
          </div>
          {nextOffset != null && (
            <div className="pj-more">
              <button className="pj-btn" onClick={() => void load(nextOffset, true)}>
                {t("Load more")}
              </button>
            </div>
          )}
        </>
      )}
    </section>
  );
}

// ---- Detail ----------------------------------------------------------------------

function Status({ ok, okLabel, missingLabel }: { ok: boolean; okLabel: string; missingLabel: string }) {
  return ok ? (
    <span className="pj-status pj-status-ok">
      <Check size={13} /> {okLabel}
    </span>
  ) : (
    <span className="pj-status pj-status-missing">
      <CircleDashed size={13} /> {missingLabel}
    </span>
  );
}

function ProjectDetail({ id, onBack, notify }: { id: string; onBack: () => void; notify: Notify }) {
  const flIcon = useFlIcon();
  const [project, setProject] = useState<Project | null>(null);
  const [samples, setSamples] = useState<Asset[]>([]);
  const [samplesNext, setSamplesNext] = useState<number | null>(null);
  const [plugins, setPlugins] = useState<Plugin[]>([]);
  const [installed, setInstalled] = useState<Set<string> | null>(null);
  const [local, setLocal] = useState<Local | null>(null);
  const [state, setState] = useState<"loading" | "ready" | "error">("loading");
  const [busy, setBusy] = useState<"open" | "zip" | null>(null);
  const [pluginTab, setPluginTab] = useState<"instrument" | "effect">("instrument");
  const renewLink = useCallback(async (index: number) => {
    const offset = Math.floor(index / ASSET_PAGE) * ASSET_PAGE;
    const page = await remote<Page<Asset>>("GET", `/v1/projects/${id}/assets?kind=sample&offset=${offset}`);
    const fresh = new Map(page.items.map((item) => [item.id, item]));
    setSamples((list) => list.map((item) => fresh.get(item.id) ?? item));
    const wanted = samples[index]?.id;
    return (wanted && fresh.get(wanted)?.previewUrl) || null;
  }, [id, samples]);
  const player = usePlayer(samples, renewLink);

  const refreshLocal = useCallback(() => {
    void call<Local>("project_local_info", { projectId: id })
      .then(setLocal)
      .catch(() => setLocal(null));
  }, [id]);

  useEffect(() => {
    let live = true;
    setState("loading");
    Promise.all([
      remote<Project>("GET", `/v1/projects/${id}`),
      remote<Page<Asset>>("GET", `/v1/projects/${id}/assets?kind=sample`),
      remote<{ items: Plugin[] }>("GET", `/v1/projects/${id}/plugins`),
    ])
      .then(([p, a, pl]) => {
        if (!live) return;
        setProject(p);
        setSamples(a.items);
        setSamplesNext(a.nextOffset);
        setPlugins(pl.items);
        if (!pl.items.some((x) => x.kind === "instrument") && pl.items.length) setPluginTab("effect");
        setState("ready");
      })
      .catch((e) => {
        if (!live) return;
        setState("error");
        notify((e as Error)?.message || String(e), true);
      });
    call<Installed[]>("scan_plugins")
      .then((list) => live && setInstalled(new Set(list.map((p) => p.key).filter(Boolean))))
      .catch(() => live && setInstalled(new Set()));
    refreshLocal();
    return () => {
      live = false;
    };
  }, [id, notify, refreshLocal]);

  const loadMoreSamples = useCallback(async () => {
    if (samplesNext == null) return;
    try {
      const page = await remote<Page<Asset>>("GET", `/v1/projects/${id}/assets?kind=sample&offset=${samplesNext}`);
      setSamples((prev) => [...prev, ...page.items]);
      setSamplesNext(page.nextOffset);
    } catch (e) {
      notify((e as Error)?.message || String(e), true);
    }
  }, [id, samplesNext, notify]);

  const flInstalled = local?.flInstalled ?? false;

  /** Whether this computer can load the plugin. FL's own plugins come with FL. */
  const isInstalled = useCallback(
    (plugin: Plugin): boolean => {
      if (plugin.source === "native") return flInstalled;
      if (!installed || installed.size === 0) return false;
      const keys = [plugin.pluginKey, slug(plugin.displayName)].filter(Boolean);
      if (keys.some((k) => installed.has(k))) return true;
      return [...installed].some((have) => keys.some((k) => k.length >= 3 && (have.includes(k) || k.includes(have))));
    },
    [installed, flInstalled],
  );

  const openInFl = useCallback(async () => {
    setBusy("open");
    try {
      const path = await call<string>("prepare_project", { projectId: id });
      await call<void>("open_project_in_fl", { path });
      notify(t("Opening in FL Studio…"));
      refreshLocal();
    } catch (e) {
      notify((e as Error)?.message || String(e), true);
    } finally {
      setBusy(null);
    }
  }, [id, notify, refreshLocal]);

  const downloadZip = useCallback(async () => {
    if (!project) return;
    setBusy("zip");
    try {
      const saved = await call<string | null>("export_project_zip", { projectId: id, fileName: project.title });
      if (saved) notify(t("Project ZIP saved"));
    } catch (e) {
      notify((e as Error)?.message || String(e), true);
    } finally {
      setBusy(null);
    }
  }, [id, project, notify]);

  if (state !== "ready" || !project) {
    return (
      <section className="page-layout pj-page">
        <BackBar onBack={onBack} />
        <div className="pj-note">
          {state === "loading" ? (
            <>
              <LoaderCircle className="spin" size={20} /> {t("Loading…")}
            </>
          ) : (
            t("Could not load this project.")
          )}
        </div>
      </section>
    );
  }

  const instruments = plugins.filter((p) => p.kind === "instrument");
  const effects = plugins.filter((p) => p.kind !== "instrument");
  const shown = pluginTab === "instrument" ? instruments : effects;
  // Compatibility: FL itself, each third-party plugin, and FL's own plugins as one line.
  const thirdParty = plugins.filter((p) => p.source !== "native");
  const nativeCount = plugins.length - thirdParty.length;
  const checks = [
    flInstalled,
    ...thirdParty.map((p) => isInstalled(p)),
    ...(nativeCount ? [flInstalled] : []),
  ];
  const ready = checks.filter(Boolean).length;
  const nowPlaying = player.current != null ? samples[player.current] : null;

  return (
    <section className={`page-layout pj-page pjd ${nowPlaying ? "pjd-has-player" : ""}`}>
      <BackBar onBack={onBack} />

      <div className="pjd-banner">
        {project.coverUrl ? (
          <img src={project.coverUrl} alt="" draggable={false} />
        ) : (
          <div className="pjd-banner-ph">
            <img src={brand.mark} alt="" draggable={false} />
            <b>{initials(project.title)}</b>
          </div>
        )}
      </div>

      <div className="pjd-head">
        <div className="pjd-titles">
          <h1 className="pjd-title">{project.title}</h1>
          <ul className="pjd-meta">
            <li>
              <FlMark icon={flIcon} /> FL Studio {project.dawVersion ? flVersion(project.dawVersion) : ""}
            </li>
            <li>
              <Gauge size={16} /> {project.bpm ? `${Math.round(project.bpm * 100) / 100} BPM` : `— BPM`}
            </li>
            <li>
              <Music size={16} /> {project.key ?? t("Key unknown")}
            </li>
            <li>
              <HardDrive size={16} /> {fmtBytes(project.bytes)}
            </li>
            {project.category && <li className="pjd-chip">{project.category}</li>}
          </ul>
        </div>
        <div className="pjd-actions">
          <button className="pj-btn pj-btn-primary pjd-open" onClick={() => void openInFl()} disabled={busy !== null}>
            {busy === "open" ? <LoaderCircle className="spin" size={18} /> : <FlMark icon={flIcon} size={20} />}
            {busy === "open" ? t("Preparing…") : t("Open in FL Studio")}
          </button>
          <button className="pj-btn" onClick={() => void downloadZip()} disabled={busy !== null}>
            {busy === "zip" ? <LoaderCircle className="spin" size={17} /> : <Download size={17} />}
            {t("Download ZIP")}
          </button>
          <div className="pjd-cache" title={t("A downloaded project opens without downloading again.")}>
            {local?.cached ? <Cloud size={22} className="ok" /> : <CloudDownload size={22} />}
            <span>
              <strong>{t("Offline copy")}</strong>
              <small>{local?.cached ? `${t("Available")} (${fmtBytes(local.cacheBytes)})` : t("Not downloaded yet")}</small>
            </span>
          </div>
        </div>
      </div>
      {busy === "open" && <p className="pj-hint">{t("Downloading the project and its samples — this can take a moment for large projects.")}</p>}

      <div className="pjd-columns">
        <section className="pjd-card pjd-compat" aria-labelledby="pjd-compat-title">
          <header>
            <h2 id="pjd-compat-title">{t("Compatibility")}</h2>
            {installed == null || local == null ? (
              <LoaderCircle className="spin" size={16} />
            ) : (
              <span className={ready === checks.length ? "pjd-count ok" : "pjd-count"}>
                {ready} {t("of")} {checks.length} {t("ready")}
              </span>
            )}
          </header>
          <ul>
            <li>
              <span className="pjd-compat-name">
                <FlMark icon={flIcon} size={16} /> FL Studio {project.dawVersion ? `${flVersion(project.dawVersion)}+` : ""}
              </span>
              <Status ok={flInstalled} okLabel={t("Installed")} missingLabel={t("Missing")} />
            </li>
            {thirdParty.map((p) => (
              <li key={p.pluginKey}>
                <span className="pjd-compat-name pj-trunc">{p.displayName}</span>
                <Status ok={isInstalled(p)} okLabel={t("Installed")} missingLabel={t("Missing")} />
              </li>
            ))}
            {nativeCount > 0 && (
              <li>
                <span className="pjd-compat-name">
                  {t("FL Studio built-in plugins")} ({nativeCount})
                </span>
                <Status ok={flInstalled} okLabel={t("Included")} missingLabel={t("Missing")} />
              </li>
            )}
          </ul>
        </section>

        <section className="pjd-card pjd-plugins" aria-labelledby="pjd-plugins-title">
          <header>
            <h2 id="pjd-plugins-title">
              {t("Plugin dependencies")} <span className="pjd-dim">({plugins.length})</span>
            </h2>
            <div className="pjd-seg" role="tablist">
              <button role="tab" aria-selected={pluginTab === "instrument"} className={pluginTab === "instrument" ? "on" : ""} onClick={() => setPluginTab("instrument")}>
                <SlidersVertical size={14} /> {t("Instruments")} <span>{instruments.length}</span>
              </button>
              <button role="tab" aria-selected={pluginTab === "effect"} className={pluginTab === "effect" ? "on" : ""} onClick={() => setPluginTab("effect")}>
                <Blocks size={14} /> {t("Effects")} <span>{effects.length}</span>
              </button>
            </div>
          </header>
          {shown.length === 0 ? (
            <div className="pj-note">{t("No plugins detected.")}</div>
          ) : (
            <div className="pjd-plugin-grid">
              {shown.map((p) => (
                <article key={p.pluginKey} className="pjd-plugin">
                  <div className="pjd-plugin-art">
                    {p.iconUrl ? (
                      <img src={p.iconUrl} alt="" loading="lazy" draggable={false} />
                    ) : (
                      <span className="pjd-plugin-ph">{initials(p.displayName)}</span>
                    )}
                    {p.assetCount > 1 && <em className="pjd-uses">×{p.assetCount}</em>}
                  </div>
                  <div className="pjd-plugin-body">
                    <strong className="pj-trunc" title={p.displayName}>
                      {p.displayName}
                    </strong>
                    {installed == null && p.source !== "native" ? (
                      <span className="pj-status">
                        <LoaderCircle className="spin" size={13} />
                      </span>
                    ) : p.source === "native" ? (
                      <Status ok={flInstalled} okLabel={t("Built into FL")} missingLabel={t("Needs FL Studio")} />
                    ) : (
                      <Status ok={isInstalled(p)} okLabel={t("Installed")} missingLabel={t("Missing")} />
                    )}
                  </div>
                </article>
              ))}
            </div>
          )}
        </section>
      </div>

      <section className="pjd-card pjd-samples" aria-labelledby="pjd-samples-title">
        <header>
          <h2 id="pjd-samples-title">
            <ListMusic size={18} /> {t("Project samples")} <span className="pjd-dim">({project.sampleCount.toLocaleString()})</span>
          </h2>
        </header>
        {samples.length === 0 ? (
          <div className="pj-note">{t("No samples in this project.")}</div>
        ) : (
          <div className="pjd-table" role="table">
            <div className="pjd-row pjd-row-head" role="row">
              <span role="columnheader" />
              <span role="columnheader">{t("Sample name")}</span>
              <span role="columnheader" className="pjd-col-wave" />
              <span role="columnheader">BPM</span>
              <span role="columnheader">{t("Key")}</span>
              <span role="columnheader">{t("Length")}</span>
            </div>
            {samples.map((s, i) => {
              const on = player.current === i;
              return (
                <div key={s.id} role="row" className={`pjd-row ${on ? "on" : ""}`} onDoubleClick={() => player.toggle(i)}>
                  <span role="cell">
                    <button
                      className="pj-play"
                      onClick={() => player.toggle(i)}
                      disabled={!s.previewUrl}
                      aria-label={on && player.playing ? t("Pause") : t("Play")}
                    >
                      {on && player.playing ? <Pause size={14} /> : <Play size={14} />}
                    </button>
                  </span>
                  <span role="cell" className="pjd-name">
                    <span className="pj-trunc">{s.filename}</span>
                    {s.instrument && <small className="pj-trunc">{s.instrument}</small>}
                  </span>
                  <span role="cell" className="pjd-col-wave">
                    <Wave data={s.waveform} bars={48} progress={on && player.duration ? player.time / player.duration : undefined} />
                  </span>
                  <span role="cell" className="pjd-num">{s.bpm ? Math.round(s.bpm) : "—"}</span>
                  <span role="cell" className="pjd-num">{shortKey(s.key)}</span>
                  <span role="cell" className="pjd-num">{fmtLength(s.duration)}</span>
                </div>
              );
            })}
          </div>
        )}
        {samplesNext != null && (
          <div className="pj-more">
            <button className="pj-btn" onClick={() => void loadMoreSamples()}>
              {t("Load more")}
            </button>
          </div>
        )}
      </section>

      {nowPlaying && (
        <div className="pjd-player" role="region" aria-label={t("Player")}>
          <div className="pjd-player-now">
            <strong className="pj-trunc">{nowPlaying.filename}</strong>
            <small className="pj-trunc">{project.title}</small>
          </div>
          <div className="pjd-player-controls">
            <button className="pjd-icon-btn" onClick={() => player.step(-1)} aria-label={t("Previous")}>
              <SkipBack size={18} />
            </button>
            <button className="pjd-play-big" onClick={() => player.current != null && player.toggle(player.current)} aria-label={player.playing ? t("Pause") : t("Play")}>
              {player.playing ? <Pause size={20} /> : <Play size={20} />}
            </button>
            <button className="pjd-icon-btn" onClick={() => player.step(1)} aria-label={t("Next")}>
              <SkipForward size={18} />
            </button>
          </div>
          <Wave
            className="pjd-player-wave"
            data={nowPlaying.waveform}
            bars={96}
            progress={player.duration ? player.time / player.duration : 0}
            onSeek={player.seek}
          />
          <span className="pjd-num pjd-player-time">
            {fmtTime(player.time)} / {fmtTime(player.duration)}
          </span>
          <label className="pjd-volume">
            <Volume2 size={17} aria-hidden />
            <input
              type="range"
              min={0}
              max={1}
              step={0.01}
              value={player.volume}
              onChange={(e) => player.setVolume(Number(e.target.value))}
              aria-label={t("Volume")}
            />
          </label>
        </div>
      )}
    </section>
  );
}

function BackBar({ onBack }: { onBack: () => void }) {
  return (
    <button className="pj-back" onClick={onBack}>
      <ArrowLeft size={16} /> {t("Back to projects")}
    </button>
  );
}

export default function ProjectsPage({ notify, signedIn, onSignIn }: { notify: Notify; signedIn: boolean; onSignIn: () => void }) {
  const [selected, setSelected] = useState<string | null>(null);
  if (!signedIn)
    return (
      <section className="page-layout pj-page">
        <div className="pj-empty">
          <FolderOpen size={44} />
          <h2>{t("Sign in to open projects")}</h2>
          <p>{t("Full FL Studio projects are for members. Browsing and previewing sounds needs no account.")}</p>
          <button className="pj-btn" onClick={onSignIn}>{t("Sign in")}</button>
        </div>
      </section>
    );
  return selected ? (
    <ProjectDetail id={selected} onBack={() => setSelected(null)} notify={notify} />
  ) : (
    <ProjectGrid onOpen={setSelected} notify={notify} />
  );
}
