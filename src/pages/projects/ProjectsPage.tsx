import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft,
  Blocks,
  Check,
  ExternalLink,
  FolderOpen,
  ListMusic,
  LoaderCircle,
  Minus,
  Pause,
  Play,
  Search,
} from "lucide-react";
import { call, remote } from "../../lib/api";
import { t } from "../../lib/i18n";
import "./projects.css";

type Notify = (message: string, error?: boolean) => void;

interface Project {
  id: string;
  title: string;
  slug: string;
  category: string;
  coverUrl: string | null;
  daw: string;
  dawVersion: string;
  bpm: number | null;
  key: string | null;
  bytes: number;
  assetCount: number;
  sampleCount: number;
  pluginCount: number;
  createdAt: number;
  updatedAt: number;
}

interface Asset {
  id: string;
  kind: string;
  filename: string;
  folderPath: string;
  bytes: number;
  instrument: string;
  duration: number | null;
  previewUrl: string | null;
  waveform?: string;
}

interface Plugin {
  pluginKey: string;
  displayName: string;
  kind: string;
  iconUrl: string | null;
  assetCount: number;
}

interface Installed {
  key: string;
  name: string;
  format: string;
}

const fmtBytes = (n: number): string => {
  if (!n || n <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(4, Math.floor(Math.log(n) / Math.log(1024)));
  return `${(n / 1024 ** i).toFixed(i > 1 ? 1 : 0)} ${units[i]}`;
};
const fmtDur = (s: number | null): string => {
  if (!s) return "—";
  const m = Math.floor(s / 60);
  return `${m}:${String(Math.round(s % 60)).padStart(2, "0")}`;
};
const initials = (title: string): string => {
  const words = (title || "?").trim().split(/[\s_-]+/).filter(Boolean);
  const a = words[0]?.[0] ?? "?";
  const b = words[1]?.[0] ?? words[0]?.[1] ?? "";
  return (a + b).toUpperCase();
};

/** Fold a plugin name to the key shape the cloud and the scanner share. */
const slug = (name: string): string =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");

/** Draw a lightweight preview from the server's base64 min/max envelope. */
function WaveBars({ data }: { data?: string }) {
  const bars = useMemo(() => {
    if (!data) return [];
    let raw: string;
    try {
      raw = atob(data);
    } catch {
      return [];
    }
    const out: number[] = [];
    const step = Math.max(1, Math.floor(raw.length / 2 / 48));
    for (let i = 0; i + 1 < raw.length; i += 2 * step) {
      const lo = (raw.charCodeAt(i) << 24) >> 24;
      const hi = (raw.charCodeAt(i + 1) << 24) >> 24;
      out.push(Math.max(Math.abs(lo), Math.abs(hi)) / 127);
    }
    return out;
  }, [data]);
  if (!bars.length) return <div className="pj-wave pj-wave-empty" aria-hidden />;
  return (
    <div className="pj-wave" aria-hidden>
      {bars.map((p, i) => (
        <i key={i} style={{ height: `${Math.max(12, Math.round(p * 100))}%` }} />
      ))}
    </div>
  );
}

/** A single shared <audio>, so only one preview plays at a time. */
function usePreview() {
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [playing, setPlaying] = useState<string | null>(null);
  useEffect(
    () => () => {
      audioRef.current?.pause();
    },
    [],
  );
  const toggle = useCallback(
    (id: string, url: string | null) => {
      if (!url) return;
      const audio = (audioRef.current ??= new Audio());
      if (playing === id) {
        audio.pause();
        setPlaying(null);
        return;
      }
      audio.src = url;
      audio.onended = () => setPlaying(null);
      void audio
        .play()
        .then(() => setPlaying(id))
        .catch(() => setPlaying(null));
    },
    [playing],
  );
  return { playing, toggle };
}

// ---- Grid ------------------------------------------------------------------

function ProjectCard({ project, onOpen }: { project: Project; onOpen: () => void }) {
  const meta = [
    project.bpm ? `${Math.round(project.bpm)} BPM` : null,
    `${project.sampleCount.toLocaleString()} ${t("samples")}`,
    `${project.pluginCount} ${t("plugins")}`,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <button className="pj-card" onClick={onOpen} title={project.title}>
      <span className="pj-cover">
        {project.coverUrl ? (
          <img src={project.coverUrl} alt="" loading="lazy" draggable={false} />
        ) : (
          <span className="pj-cover-ph">{initials(project.title)}</span>
        )}
      </span>
      <span className="pj-card-body">
        <strong className="pj-trunc">{project.title}</strong>
        <small className="pj-trunc">{meta}</small>
        <span className="pj-tags">
          <em className="pj-tag pj-tag-daw">FL {project.dawVersion || "Studio"}</em>
          {project.category && <em className="pj-tag">{project.category}</em>}
          <em className="pj-tag">{fmtBytes(project.bytes)}</em>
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
        const page = await remote<{ items: Project[]; nextOffset: number | null }>("GET", `/v1/projects?${params}`);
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
        <div>
          <h1 className="pj-title">{t("Project Library")}</h1>
          <p className="pj-sub">{t("Full FL Studio projects — preview their samples, check plugins, and open them in FL.")}</p>
        </div>
      </header>

      <div className="pj-toolbar">
        <div className="pj-search">
          <Search size={16} />
          <input
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder={t("Search projects")}
            aria-label={t("Search projects")}
          />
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

// ---- Detail ----------------------------------------------------------------

function ProjectDetail({ id, onBack, notify }: { id: string; onBack: () => void; notify: Notify }) {
  const [project, setProject] = useState<Project | null>(null);
  const [samples, setSamples] = useState<Asset[]>([]);
  const [plugins, setPlugins] = useState<Plugin[]>([]);
  const [installed, setInstalled] = useState<Set<string> | null>(null);
  const [tab, setTab] = useState<"samples" | "plugins">("samples");
  const [state, setState] = useState<"loading" | "ready" | "error">("loading");
  const [preparing, setPreparing] = useState(false);
  const { playing, toggle } = usePreview();

  useEffect(() => {
    let live = true;
    setState("loading");
    Promise.all([
      remote<Project>("GET", `/v1/projects/${id}`),
      remote<{ items: Asset[] }>("GET", `/v1/projects/${id}/assets?kind=sample`),
      remote<{ items: Plugin[] }>("GET", `/v1/projects/${id}/plugins`),
    ])
      .then(([p, a, pl]) => {
        if (!live) return;
        setProject(p);
        setSamples(a.items);
        setPlugins(pl.items);
        setState("ready");
      })
      .catch((e) => {
        if (!live) return;
        setState("error");
        notify((e as Error)?.message || String(e), true);
      });
    // Scan installed plugins in parallel; a failure just leaves the badges unknown.
    call<Installed[]>("scan_plugins")
      .then((list) => live && setInstalled(new Set(list.map((p) => p.key).filter(Boolean))))
      .catch(() => live && setInstalled(new Set()));
    return () => {
      live = false;
    };
  }, [id, notify]);

  const isInstalled = useCallback(
    (plugin: Plugin): boolean => {
      if (!installed || installed.size === 0) return false;
      const keys = [plugin.pluginKey, slug(plugin.displayName)].filter(Boolean);
      if (keys.some((k) => installed.has(k))) return true;
      // Substring match, as the native scanner does, guarded against tiny keys.
      return [...installed].some((have) =>
        keys.some((k) => k.length >= 3 && (have.includes(k) || k.includes(have))),
      );
    },
    [installed],
  );

  const openInFl = useCallback(async () => {
    setPreparing(true);
    try {
      const path = await call<string>("prepare_project", { projectId: id });
      await call<void>("open_project_in_fl", { path });
      notify(t("Opening in FL Studio…"));
    } catch (e) {
      notify((e as Error)?.message || String(e), true);
    } finally {
      setPreparing(false);
    }
  }, [id, notify]);

  if (state === "loading") {
    return (
      <section className="page-layout pj-page">
        <BackBar onBack={onBack} />
        <div className="pj-note">
          <LoaderCircle className="spin" size={20} /> {t("Loading…")}
        </div>
      </section>
    );
  }
  if (state === "error" || !project) {
    return (
      <section className="page-layout pj-page">
        <BackBar onBack={onBack} />
        <div className="pj-note">{t("Could not load this project.")}</div>
      </section>
    );
  }

  const meta = [
    `FL Studio ${project.dawVersion}`.trim(),
    project.bpm ? `${Math.round(project.bpm)} BPM` : null,
    project.key,
    fmtBytes(project.bytes),
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <section className="page-layout pj-page">
      <BackBar onBack={onBack} />
      <div className="pj-hero">
        <div className="pj-hero-cover">
          {project.coverUrl ? (
            <img src={project.coverUrl} alt="" draggable={false} />
          ) : (
            <span className="pj-cover-ph pj-cover-ph-lg">{initials(project.title)}</span>
          )}
        </div>
        <div className="pj-hero-info">
          <h1 className="pj-title">{project.title}</h1>
          <p className="pj-sub">{meta}</p>
          <div className="pj-tags">
            {project.category && <em className="pj-tag">{project.category}</em>}
            <em className="pj-tag">
              {project.sampleCount.toLocaleString()} {t("samples")}
            </em>
            <em className="pj-tag">
              {project.pluginCount} {t("plugins")}
            </em>
          </div>
          <div className="pj-actions">
            <button className="pj-btn pj-btn-primary" onClick={() => void openInFl()} disabled={preparing}>
              {preparing ? <LoaderCircle className="spin" size={16} /> : <ExternalLink size={16} />}
              {preparing ? t("Preparing…") : t("Open in FL Studio")}
            </button>
          </div>
          {preparing && <p className="pj-hint">{t("Downloading the project and its samples — this can take a moment for large projects.")}</p>}
        </div>
      </div>

      <div className="pj-tabs" role="tablist">
        <button role="tab" aria-selected={tab === "samples"} className={tab === "samples" ? "on" : ""} onClick={() => setTab("samples")}>
          <ListMusic size={16} /> {t("Samples")} <span>{project.sampleCount.toLocaleString()}</span>
        </button>
        <button role="tab" aria-selected={tab === "plugins"} className={tab === "plugins" ? "on" : ""} onClick={() => setTab("plugins")}>
          <Blocks size={16} /> {t("Plugins")} <span>{project.pluginCount}</span>
        </button>
      </div>

      {tab === "samples" ? (
        <div className="pj-samples">
          {samples.length === 0 ? (
            <div className="pj-note">{t("No samples in this project.")}</div>
          ) : (
            samples.map((s) => {
              const on = playing === s.id;
              return (
                <div key={s.id} className={`pj-srow ${on ? "on" : ""}`}>
                  <button
                    className="pj-play"
                    onClick={() => toggle(s.id, s.previewUrl)}
                    disabled={!s.previewUrl}
                    aria-label={on ? t("Pause") : t("Play")}
                  >
                    {on ? <Pause size={15} /> : <Play size={15} />}
                  </button>
                  <WaveBars data={s.waveform} />
                  <div className="pj-srow-name">
                    <span className="pj-trunc">{s.filename}</span>
                    <small className="pj-trunc">{s.instrument || s.folderPath || t("Sample")}</small>
                  </div>
                  <span className="pj-srow-dur">{fmtDur(s.duration)}</span>
                </div>
              );
            })
          )}
        </div>
      ) : (
        <div className="pj-plugins">
          {plugins.length === 0 ? (
            <div className="pj-note">{t("No plugins detected.")}</div>
          ) : (
            plugins.map((p) => {
              const have = isInstalled(p);
              return (
                <div key={p.pluginKey} className="pj-pcard">
                  {p.iconUrl ? (
                    <img className="pj-picon" src={p.iconUrl} alt="" draggable={false} />
                  ) : (
                    <span className="pj-picon pj-picon-ph">{initials(p.displayName)}</span>
                  )}
                  <div className="pj-pcard-body">
                    <strong className="pj-trunc">{p.displayName}</strong>
                    <small className="pj-trunc">{p.kind || t("Plugin")}</small>
                  </div>
                  {installed == null ? null : have ? (
                    <span className="pj-badge pj-badge-ok" title={t("Installed")}>
                      <Check size={13} /> {t("Installed")}
                    </span>
                  ) : (
                    <span className="pj-badge pj-badge-missing" title={t("Not installed")}>
                      <Minus size={13} /> {t("Missing")}
                    </span>
                  )}
                </div>
              );
            })
          )}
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

export default function ProjectsPage({ notify }: { notify: Notify }) {
  const [selected, setSelected] = useState<string | null>(null);
  return selected ? (
    <ProjectDetail id={selected} onBack={() => setSelected(null)} notify={notify} />
  ) : (
    <ProjectGrid onOpen={setSelected} notify={notify} />
  );
}
