/** Downloads: find a song or paste a link, download it, see what was saved. */

import { useCallback, useEffect, useRef, useState, type CSSProperties } from "react";
import { AnimatePresence, motion } from "motion/react";
import { AlertCircle, ArrowDownToLine, Check, FolderOpen, Loader2, Music, Puzzle, RotateCcw, Search, Sparkles, Video, X, Zap } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { currentLanguage, t } from "../../lib/i18n";
import { ServiceIcon } from "./ServiceIcons";
import {
  explainError,
  formatDuration,
  formatFileSize,
  formatRelativeTime,
  getServiceMeta,
  linkService,
  LOGIN_SERVICES,
  MATCHED_SERVICES,
  MUSIC_SERVICES,
  SERVICES,
  YT_SEARCHABLE,
  type DownloadJob,
  type DownloadMode,
  type DownloadQuality,
  type ExtensionInfo,
  type HistoryEntry,
  type SearchResult,
  type StorageInfo,
  type StreamingService,
} from "./types";
import "./downloads.css";

const QUALITIES: Record<DownloadMode, { value: DownloadQuality; label: string; detail: string }[]> = {
  audio: [
    { value: "lossless", label: "FLAC, no further loss", detail: "Best source, saved without further loss. Large files." },
    { value: "high", label: "MP3 320 kbps", detail: "Plays everywhere" },
    { value: "standard", label: "M4A original", detail: "The site's own audio, fastest" },
  ],
  video: [
    { value: "best_video", label: "Sharpest available", detail: "Up to 4K, MP4" },
    { value: "standard_video", label: "720p", detail: "Smaller files, faster to download" },
  ],
};
const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? "";

export default function DownloadsPage({ notify }: { notify: (msg: string, error?: boolean) => void }) {
  const [tab, setTab] = useState<"download" | "history">("download");
  const [mode, setMode] = useState<DownloadMode>("audio");
  const [quality, setQuality] = useState<DownloadQuality>("lossless");
  const [source, setSource] = useState<StreamingService>("youtube");
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<SearchResult[] | null>(null);
  const [problem, setProblem] = useState("");
  const [searching, setSearching] = useState(false);
  const [jobs, setJobs] = useState<DownloadJob[]>([]);
  const [ready, setReady] = useState<boolean | null>(null);
  const [installing, setInstalling] = useState(false);
  const [folder, setFolder] = useState("");
  const [extInfo, setExtInfo] = useState<ExtensionInfo | null>(null);
  const [credServices, setCredServices] = useState<Set<string>>(new Set());
  const [showPlatforms, setShowPlatforms] = useState(false);
  const latest = useRef(0);

  const loadJobs = useCallback(() => invoke<DownloadJob[]>("downloader_list_jobs").then(setJobs).catch(() => {}), []);

  useEffect(() => {
    invoke<{ ready: boolean }>("downloader_status").then((s) => setReady(s.ready)).catch(() => setReady(false));
    invoke<string>("downloader_get_dir").then(setFolder).catch(() => {});
    invoke<ExtensionInfo>("downloader_list_extensions").then(setExtInfo).catch(() => {});
    invoke<Record<string, boolean>>("downloader_creds_status").then((status) => {
      const active = new Set<string>();
      for (const [svc, has] of Object.entries(status)) if (has) active.add(svc);
      if (active.has("deezer")) { active.add("spotify"); active.add("apple_music"); }
      setCredServices(active);
    }).catch(() => {});
    const stops = [
      listen<DownloadJob>("downloader:job", ({ payload }) =>
        setJobs((all) =>
          all.some((j) => j.id === payload.id)
            ? all.map((j) => (j.id === payload.id ? payload : j))
            : [payload, ...all].sort((a, b) => b.order - a.order),
        ),
      ),
      listen<string>("downloader:removed", ({ payload }) => setJobs((all) => all.filter((j) => j.id !== payload))),
    ];
    void loadJobs();
    return () => stops.forEach((stop) => void stop.then((f) => f()).catch(() => {}));
  }, [loadJobs]);

  const link = linkService(query);
  const hasExtensions = (extInfo?.extensions.length ?? 0) > 0;
  const directServices = new Set(extInfo?.services ?? []);
  const isDirectService = (svc: StreamingService) => directServices.has(svc) || credServices.has(svc) || YT_SEARCHABLE.includes(svc) || svc === "bandcamp";

  const find = useCallback(
    async (text: string) => {
      const wanted = text.trim();
      if (!wanted) return;
      const turn = ++latest.current;
      setSearching(true);
      setProblem("");
      try {
        const found = linkService(wanted)
          ? await invoke<SearchResult[]>("downloader_search_url", { url: wanted })
          : await invoke<SearchResult[]>("downloader_search", { query: wanted, service: source, maxResults: 20 });
        if (turn === latest.current) setResults(found);
      } catch (e) {
        if (turn !== latest.current) return;
        setResults(null);
        setProblem(String(e));
      } finally {
        if (turn === latest.current) setSearching(false);
      }
    },
    [source],
  );

  const clear = () => {
    latest.current++;
    setQuery("");
    setResults(null);
    setProblem("");
    setSearching(false);
  };

  const changeMode = (next: DownloadMode) => {
    setMode(next);
    setQuality(QUALITIES[next][0].value);
    if (next === "video") setSource("youtube");
  };

  const act = async (work: () => Promise<unknown>) => {
    try {
      await work();
      await loadJobs();
    } catch (e) {
      notify(t(explainError(String(e))), true);
    }
  };
  const download = (result: SearchResult) => act(() => invoke("downloader_enqueue", { result, quality }));
  const retry = (jobId: string) => act(() => invoke("downloader_retry", { jobId }));
  const cancel = (jobId: string) => act(() => invoke("downloader_cancel", { jobId }));
  const clearFinished = () => act(() => invoke("downloader_clear_finished"));
  const reveal = (path: string) => void invoke("downloader_reveal", { path }).catch((e) => notify(String(e), true));

  const install = async () => {
    setInstalling(true);
    try {
      await invoke("downloader_init");
      setReady(true);
    } catch (e) {
      notify(t(explainError(String(e))), true);
    } finally {
      setInstalling(false);
    }
  };

  const chooseFolder = async () => {
    try {
      const chosen = await invoke<string | null>("downloader_choose_dir");
      if (chosen) setFolder(chosen);
    } catch (e) {
      notify(String(e), true);
    }
  };

  if (ready === null) return <Loader2 className="spin page-loading" aria-label={t("Loading…")} />;
  if (!ready)
    return (
      <div className="dl-page">
        <section className="dl-setup">
          <Stack />
          <h2>{t("Set up downloads")}</h2>
          <p>{t("R9-CLOUD needs a few tools to fetch and convert files. About 200 MB, once only.")}</p>
          <button className="dl-primary" onClick={install} disabled={installing}>
            {installing ? <Loader2 size={18} className="spin" /> : <ArrowDownToLine size={18} />}
            {t(installing ? "Installing…" : "Install & Start")}
          </button>
        </section>
      </div>
    );

  const matched = results?.find((r) => r.matched_from)?.matched_from;
  const finished = jobs.some((j) => j.status === "done" || j.status === "failed");

  return (
    <div className="dl-page">
      <header className="dl-top">
        <h1>{t("Download music and video")}</h1>
        <div className="dl-switch" role="tablist">
          {(["download", "history"] as const).map((id) => (
            <Choice key={id} group="tab" on={tab === id} role="tab" onClick={() => setTab(id)}>
              {t(id === "download" ? "Download" : "History")}
            </Choice>
          ))}
        </div>
        <button className="dl-folder" onClick={chooseFolder} title={`${t("Download folder")}: ${folder}`}>
          <FolderOpen size={16} />
          <span>{folderName(folder)}</span>
        </button>
      </header>

      {tab === "history" ? (
        <HistoryList folder={folder} onReveal={reveal} notify={notify} />
      ) : (
        <>
          <form
            className="dl-finder"
            data-link={link ? "true" : undefined}
            style={{ "--svc": getServiceMeta(link ?? source).color } as CSSProperties}
            onSubmit={(e) => {
              e.preventDefault();
              void find(query);
            }}
          >
            <div className="dl-box">
              <AnimatePresence mode="wait" initial={false}>
                <motion.span
                  key={link ?? "search"}
                  className="dl-box-icon"
                  initial={{ scale: 0.4, rotate: -30, opacity: 0 }}
                  animate={{ scale: 1, rotate: 0, opacity: 1 }}
                  exit={{ scale: 0.4, opacity: 0 }}
                  transition={{ type: "spring", stiffness: 520, damping: 24 }}
                >
                  {link ? <ServiceIcon service={link} size={24} /> : <Search size={20} />}
                </motion.span>
              </AnimatePresence>
              <input
                type="text"
                value={query}
                spellCheck={false}
                aria-label={t(mode === "video" ? "Video name, or paste a link" : "Song name, artist, or paste a link")}
                placeholder={t(mode === "video" ? "Video name, or paste a link" : "Song name, artist, or paste a link")}
                onChange={(e) => setQuery(e.target.value)}
                onPaste={(e) => {
                  const text = e.clipboardData.getData("text").trim();
                  if (!linkService(text)) return;
                  e.preventDefault();
                  setQuery(text);
                  void find(text);
                }}
              />
              {query && (
                <button type="button" className="dl-icon" onClick={clear} aria-label={t("Clear text")}>
                  <X size={16} />
                </button>
              )}
              <button className="dl-primary" disabled={!query.trim() || searching}>
                {searching && <Loader2 size={16} className="spin" />}
                {t(link ? "Open link" : "Search")}
              </button>
            </div>
            <div className="dl-options">
              <div className="dl-switch">
                <Choice group="mode" on={mode === "audio"} onClick={() => changeMode("audio")}>
                  <Music size={15} /> {t("Music")}
                </Choice>
                <Choice group="mode" on={mode === "video"} onClick={() => changeMode("video")}>
                  <Video size={15} /> {t("Video")}
                </Choice>
              </div>
              <label className="dl-quality">
                <span>{t("Quality")}</span>
                <select value={quality} onChange={(e) => setQuality(e.target.value as DownloadQuality)}>
                  {QUALITIES[mode].map((q) => (
                    <option key={q.value} value={q.value}>{t(q.label)}</option>
                  ))}
                </select>
                <small>{t(QUALITIES[mode].find((q) => q.value === quality)?.detail ?? "")}</small>
              </label>
              {mode === "audio" && !link && (
                <div className="dl-platform-row">
                  <button
                    type="button"
                    className="dl-platform-toggle"
                    onClick={() => setShowPlatforms(!showPlatforms)}
                    aria-expanded={showPlatforms}
                    title={t("Choose platform")}
                  >
                    <ServiceIcon service={source} size={18} />
                    <span>{getServiceMeta(source).label}</span>
                    {isDirectService(source) ? (
                      <em className="dl-direct-badge"><Zap size={11} /> {t("Direct")}</em>
                    ) : (
                      <em className="dl-yt-badge">{t("via YouTube")}</em>
                    )}
                  </button>
                  {showPlatforms && (
                    <div className="dl-platform-grid" role="listbox" aria-label={t("Search in")}>
                      {MUSIC_SERVICES.map((s) => (
                        <button
                          key={s.id}
                          type="button"
                          role="option"
                          aria-selected={source === s.id}
                          className="dl-platform-item"
                          data-active={source === s.id}
                          data-direct={isDirectService(s.id)}
                          onClick={() => { setSource(s.id); setShowPlatforms(false); }}
                        >
                          <ServiceIcon service={s.id} size={22} />
                          <span>{s.label}</span>
                          {isDirectService(s.id) ? (
                            <Zap size={10} className="dl-zap" />
                          ) : (
                            <small>{t("YT")}</small>
                          )}
                        </button>
                      ))}
                      {!hasExtensions && (
                        <button
                          type="button"
                          className="dl-platform-ext"
                          onClick={() => {
                            setShowPlatforms(false);
                            invoke("downloader_install_extension_dialog").then(() => {
                              invoke<ExtensionInfo>("downloader_list_extensions").then(setExtInfo).catch(() => {});
                            }).catch((e) => notify(String(e), true));
                          }}
                        >
                          <Puzzle size={16} />
                          <span>{t("Install extensions for direct streaming downloads")}</span>
                        </button>
                      )}
                    </div>
                  )}
                </div>
              )}
            </div>
          </form>

          <div className="dl-columns" data-both={jobs.length > 0 && (results || searching || problem) ? "true" : undefined}>
            {searching ? (
              <section className="dl-results" aria-busy="true">
                {[0, 1, 2, 3, 4].map((i) => (
                  <div key={i} className="dl-row dl-ghost" style={{ "--i": i } as CSSProperties}>
                    <span className="dl-cover" /><span className="dl-text"><i /><i /></span>
                  </div>
                ))}
              </section>
            ) : problem ? (
              <Problem raw={problem} onRetry={() => void find(query)} />
            ) : results ? (
              <section className="dl-results">
                {matched && !isDirectService(matched) && (
                  <p className="dl-matched">
                    <ServiceIcon service={matched} size={20} />
                    <span>
                      <strong>{t("Matched from")} {getServiceMeta(matched).label}</strong>{" "}
                      {t("Closest first. Check the artist and length before downloading.")}
                    </span>
                  </p>
                )}
                {matched && isDirectService(matched) && (
                  <p className="dl-matched dl-direct-info">
                    <Sparkles size={18} />
                    <span>
                      <strong>{t("Direct from")} {getServiceMeta(matched).label}</strong>{" "}
                      {t("Original quality, straight from the streaming service.")}
                    </span>
                  </p>
                )}
                {results.length === 0 && <p className="dl-none">{t("Nothing found. Try other words.")}</p>}
                {results.map((r, i) => (
                  <motion.article
                    key={r.url}
                    className="dl-row"
                    initial={{ opacity: 0, y: 14 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ delay: Math.min(i, 8) * 0.035, duration: 0.28, ease: [0.2, 0.8, 0.2, 1] }}
                  >
                    <Cover src={r.thumbnail} service={r.service} />
                    <div className="dl-text">
                      <strong title={r.title}>{r.title}</strong>
                      <span>
                        {r.artist}
                        {r.live ? <em className="dl-live">{t("Live")}</em> : r.duration_secs ? <time>{formatDuration(r.duration_secs)}</time> : null}
                      </span>
                    </div>
                    <ResultButton
                      job={jobs.find((j) => j.url === r.url && j.quality === quality)}
                      live={r.live}
                      onDownload={() => void download(r)}
                    />
                  </motion.article>
                ))}
              </section>
            ) : (
              jobs.length === 0 && <Start hasExtensions={hasExtensions} directServices={directServices} />
            )}

            {jobs.length > 0 && (
              <section className="dl-jobs">
                <header>
                  <h2>{t("In progress and finished")}</h2>
                  {finished && <button className="dl-quiet" onClick={clearFinished}>{t("Clear finished")}</button>}
                </header>
                <AnimatePresence initial={false} mode="popLayout">
                  {jobs.map((job) => (
                    <JobCard key={job.id} job={job} onRetry={retry} onCancel={cancel} onReveal={reveal} />
                  ))}
                </AnimatePresence>
              </section>
            )}
          </div>
        </>
      )}
    </div>
  );
}

function Choice({ group, on, role, onClick, children }: {
  group: string; on: boolean; role?: string; onClick: () => void; children: React.ReactNode;
}) {
  return (
    <button type="button" role={role} aria-selected={role ? on : undefined} aria-pressed={role ? undefined : on} data-on={on} onClick={onClick}>
      {on && <motion.i layoutId={`dl-${group}`} className="dl-thumb" transition={{ type: "spring", stiffness: 480, damping: 36 }} />}
      <span>{children}</span>
    </button>
  );
}

/** A cover. With `progress` it stands grey and fills with its own colours. */
function Cover({ src, service, progress }: { src?: string | null; service: StreamingService; progress?: number }) {
  const [broken, setBroken] = useState(false);
  const picture = (className?: string) =>
    src && !broken ? (
      <img className={className} src={src} alt="" loading="lazy" referrerPolicy="no-referrer" draggable={false} onError={() => setBroken(true)} />
    ) : (
      <span className={`dl-blank ${className ?? ""}`}><Music size={22} /></span>
    );
  return (
    <span className="dl-cover" data-filling={progress !== undefined ? "true" : undefined} style={{ "--p": progress ?? 1 } as CSSProperties}>
      {picture()}
      {progress !== undefined && picture("dl-fill")}
      <span className="dl-badge"><ServiceIcon service={service} size={14} /></span>
    </span>
  );
}

function ResultButton({ job, live, onDownload }: { job?: DownloadJob; live?: boolean; onDownload: () => void }) {
  if (job?.status === "done")
    return <span className="dl-got" role="img" aria-label={t("Downloaded")}><Check size={18} /></span>;
  if (job && job.status !== "failed")
    return (
      <span className="dl-ring" style={{ "--p": job.progress } as CSSProperties} role="progressbar" aria-valuenow={Math.round(job.progress * 100)} aria-label={job.title}>
        {job.status === "downloading" && job.progress > 0 ? Math.round(job.progress * 100) : <Loader2 size={16} className="spin" />}
      </span>
    );
  return (
    <button className="dl-get" onClick={onDownload} disabled={live} aria-label={t("Download")} title={t("Download")}>
      <ArrowDownToLine size={18} />
    </button>
  );
}

function JobCard({ job, onRetry, onCancel, onReveal }: {
  job: DownloadJob; onRetry: (id: string) => void; onCancel: (id: string) => void; onReveal: (path: string) => void;
}) {
  const running = job.status !== "done" && job.status !== "failed";
  const state =
    job.status === "queued" ? t("Waiting")
    : job.status === "converting" ? t("Saving the file")
    : job.status === "done" ? t("Saved")
    : job.progress === 0 ? t("Preparing")
    : [
        `${Math.round(job.progress * 100)}%`,
        job.speed ? `${formatFileSize(job.speed)}/s` : "",
        job.eta_secs ? `${t("left")} ${formatDuration(job.eta_secs)}` : "",
      ].filter(Boolean).join("  ");
  return (
    <motion.article
      layout
      className="dl-job"
      data-status={job.status}
      style={{ "--p": job.progress } as CSSProperties}
      initial={{ opacity: 0, scale: 0.94 }}
      animate={{ opacity: 1, scale: 1 }}
      exit={{ opacity: 0, scale: 0.94 }}
      transition={{ type: "spring", stiffness: 420, damping: 34 }}
    >
      <Cover src={job.thumbnail} service={job.service} progress={running ? job.progress : undefined} />
      <div className="dl-text">
        <strong title={job.title}>{job.title}</strong>
        {job.status === "failed" ? (
          <span className="dl-why" title={job.error ?? ""}>{t(explainError(job.error ?? ""))}</span>
        ) : (
          <span>
            <b>{job.format?.toUpperCase()}</b>
            <span className="dl-state" aria-live="polite">{state}</span>
          </span>
        )}
      </div>
      <div className="dl-actions">
        {job.status === "done" && job.output_path && (
          <button className="dl-icon" onClick={() => onReveal(job.output_path!)} aria-label={t("Show in folder")} title={t("Show in folder")}>
            <FolderOpen size={17} />
          </button>
        )}
        {job.status === "failed" && (
          <button className="dl-icon" onClick={() => onRetry(job.id)} aria-label={t("Try again")} title={t("Try again")}>
            <RotateCcw size={17} />
          </button>
        )}
        <button
          className="dl-icon"
          onClick={() => onCancel(job.id)}
          aria-label={t(running ? "Stop download" : "Remove from list")}
          title={t(running ? "Stop download" : "Remove from list")}
        >
          <X size={17} />
        </button>
      </div>
      {running && <span className="dl-line" data-busy={job.progress === 0 || job.status === "converting" ? "true" : undefined} />}
    </motion.article>
  );
}

function Problem({ raw, onRetry }: { raw: string; onRetry: () => void }) {
  return (
    <section className="dl-problem" role="alert">
      <AlertCircle size={22} />
      <div>
        <strong>{t(explainError(raw))}</strong>
        <small>{raw}</small>
      </div>
      <button className="dl-quiet" onClick={onRetry}>{t("Try again")}</button>
    </section>
  );
}

/** Three sleeves that fan out: this page's own picture. */
function Stack() {
  return (
    <div className="dl-stack" aria-hidden="true">
      <span><ServiceIcon service="soundcloud" size={40} /></span>
      <span><ServiceIcon service="tiktok" size={40} /></span>
      <span><ArrowDownToLine size={44} /></span>
    </div>
  );
}

function Start({ hasExtensions, directServices }: { hasExtensions: boolean; directServices: Set<string> }) {
  const icons = (ids: StreamingService[], badge?: React.ReactNode) => (
    <ul>
      {ids.map((id) => (
        <li key={id}><ServiceIcon service={id} size={22} /> {getServiceMeta(id).label} {badge}</li>
      ))}
    </ul>
  );
  const directList = SERVICES.map((s) => s.id).filter((id) =>
    !MATCHED_SERVICES.includes(id) && !LOGIN_SERVICES.includes(id) && (directServices.has(id) || YT_SEARCHABLE.includes(id) || id === "bandcamp"),
  );
  const resolvedList = hasExtensions ? MATCHED_SERVICES : [];
  const fallbackList = hasExtensions ? [] : MATCHED_SERVICES;

  return (
    <section className="dl-start">
      <Stack />
      <div>
        <h2>{t("Find a song or paste a link")}</h2>
        <p>{t("Paste a link and it opens straight away.")}</p>

        <h3><Zap size={13} /> {t("Downloads directly from")}</h3>
        {icons(directList)}

        {hasExtensions && resolvedList.length > 0 && (
          <>
            <h3><Sparkles size={13} /> {t("Finds the best quality via extensions")}</h3>
            {icons(resolvedList)}
          </>
        )}

        {!hasExtensions && fallbackList.length > 0 && (
          <>
            <h3>{t("Finds the same song on YouTube for links from")}</h3>
            {icons(fallbackList)}
            <p className="dl-ext-hint">
              <Puzzle size={14} />
              <span>{t("Install Flacora extensions for direct streaming quality instead of YouTube.")}</span>
            </p>
          </>
        )}
      </div>
    </section>
  );
}

function HistoryList({ folder, onReveal, notify }: {
  folder: string; onReveal: (path: string) => void; notify: (msg: string, error?: boolean) => void;
}) {
  const [entries, setEntries] = useState<HistoryEntry[] | null>(null);
  const [storage, setStorage] = useState<StorageInfo | null>(null);
  useEffect(() => {
    invoke<HistoryEntry[]>("downloader_history").then(setEntries).catch(() => setEntries([]));
    invoke<StorageInfo>("downloader_storage_info").then(setStorage).catch(() => {});
  }, [folder]);
  const change = async (command: string, args: Record<string, unknown>, next: HistoryEntry[]) => {
    try {
      await invoke(command, args);
      setEntries(next);
    } catch (e) {
      notify(String(e), true);
    }
  };
  if (!entries) return <Loader2 className="spin page-loading" aria-label={t("Loading…")} />;
  if (!entries.length)
    return (
      <section className="dl-start">
        <Stack />
        <div>
          <h2>{t("No download history yet")}</h2>
          <p>{t("Your completed downloads will appear here")}</p>
        </div>
      </section>
    );
  return (
    <section className="dl-results">
      <header>
        <p title={folder}>{storage && `${storage.total_files} ${t("files in this folder")} (${storage.total_size_human})`}</p>
        <button className="dl-quiet" onClick={() => void change("downloader_clear_history", {}, [])} title={t("Removes it from this list only. The file stays.")}>
          {t("Clear")}
        </button>
      </header>
      <AnimatePresence initial={false}>
        {entries.map((e) => (
          <motion.article key={e.id} layout className="dl-row" exit={{ opacity: 0, x: 24 }} transition={{ duration: 0.2 }}>
            <Cover src={e.thumbnail} service={e.service} />
            <div className="dl-text">
              <strong title={e.title}>{e.title}</strong>
              <span>
                <b>{e.format.toUpperCase()}</b> {e.artist}
                <time>{formatFileSize(e.file_size)}</time>
                <time>{formatRelativeTime(e.downloaded_at, currentLanguage())}</time>
              </span>
            </div>
            <div className="dl-actions">
              <button className="dl-icon" onClick={() => onReveal(e.file_path)} aria-label={t("Show in folder")} title={t("Show in folder")}>
                <FolderOpen size={17} />
              </button>
              <button
                className="dl-icon"
                onClick={() => void change("downloader_delete_history", { entryId: e.id }, entries.filter((x) => x.id !== e.id))}
                aria-label={t("Remove from list")}
                title={t("Removes it from this list only. The file stays.")}
              >
                <X size={17} />
              </button>
            </div>
          </motion.article>
        ))}
      </AnimatePresence>
    </section>
  );
}
