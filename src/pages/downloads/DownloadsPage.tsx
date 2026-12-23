/**
 * Downloads page — search and download music + video clips from any platform.
 * Supports: YouTube, Spotify, Apple Music, Tidal, Qobuz, Deezer, SoundCloud,
 * Bandcamp, TikTok, Instagram, Twitter/X, Facebook, Reddit, Twitch, Vimeo,
 * Dailymotion, Bilibili — all in highest quality.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  CheckCircle2,
  ChevronDown,
  Clock,
  Download,
  Film,
  FolderOpen,
  HardDrive,
  History,
  Link2,
  Loader2,
  Music,
  RefreshCw,
  Search,
  Trash2,
  Video,
  X,
  XCircle,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { t } from "../../lib/i18n";
import { ServiceIcon } from "./ServiceIcons";
import {
  formatDuration,
  formatFileSize,
  formatRelativeTime,
  getServiceMeta,
  MUSIC_SERVICES,
  SERVICES,
  VIDEO_SERVICES,
  type DownloadJob,
  type DownloadQuality,
  type HistoryEntry,
  type ProgressEvent,
  type SearchResult,
  type StorageInfo,
  type StreamingService,
} from "./types";
import "./downloads.css";

type PageTab = "download" | "history";
type ModeTab = "music" | "video";

const AUDIO_QUALITIES: { value: DownloadQuality; label: string; detail: string }[] = [
  { value: "lossless", label: "Lossless", detail: "FLAC / ALAC" },
  { value: "high", label: "High", detail: "MP3 320kbps" },
  { value: "standard", label: "Standard", detail: "AAC 256kbps" },
];

const VIDEO_QUALITIES: { value: DownloadQuality; label: string; detail: string }[] = [
  { value: "best_video", label: "Best", detail: "4K / 1080p MP4" },
  { value: "standard_video", label: "Standard", detail: "720p MP4" },
];

export default function DownloadsPage({ notify }: { notify: (msg: string, error?: boolean) => void }) {
  const [pageTab, setPageTab] = useState<PageTab>("download");
  const [mode, setMode] = useState<ModeTab>("music");
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<SearchResult[]>([]);
  const [searching, setSearching] = useState(false);
  const [jobs, setJobs] = useState<DownloadJob[]>([]);
  const [quality, setQuality] = useState<DownloadQuality>("lossless");
  const [qualityOpen, setQualityOpen] = useState(false);
  const [service, setService] = useState<StreamingService>("youtube");
  const [serviceOpen, setServiceOpen] = useState(false);
  const [urlMode, setUrlMode] = useState(false);
  const [ready, setReady] = useState<boolean | null>(null);
  const [initializing, setInitializing] = useState(false);
  const [downloadDir, setDownloadDir] = useState("");
  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [storageInfo, setStorageInfo] = useState<StorageInfo | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const qualities = mode === "video" ? VIDEO_QUALITIES : AUDIO_QUALITIES;
  const serviceList = mode === "video" ? [...VIDEO_SERVICES, ...MUSIC_SERVICES.slice(0, 2)] : MUSIC_SERVICES;

  useEffect(() => {
    invoke<{ ready: boolean }>("downloader_status")
      .then((s) => setReady(s.ready))
      .catch(() => setReady(false));
    invoke<string>("downloader_get_dir")
      .then(setDownloadDir)
      .catch(() => {});
  }, []);

  useEffect(() => {
    const unlisten = listen<ProgressEvent>("downloader:progress", (event) => {
      const ev = event.payload;
      setJobs((prev) =>
        prev.map((j) =>
          j.id === ev.job_id
            ? {
                ...j,
                status: ev.status,
                progress: ev.progress,
                output_path: ev.output_path ?? j.output_path,
                error: ev.error ?? j.error,
              }
            : j,
        ),
      );
    });
    return () => { unlisten.then((f) => f()); };
  }, []);

  useEffect(() => {
    invoke<DownloadJob[]>("downloader_list_jobs").then(setJobs).catch(() => {});
  }, []);

  // Switch quality default when mode changes.
  useEffect(() => {
    setQuality(mode === "video" ? "best_video" : "lossless");
    setService(mode === "video" ? "tiktok" : "youtube");
  }, [mode]);

  const loadHistory = useCallback(async () => {
    try {
      const h = await invoke<HistoryEntry[]>("downloader_history");
      setHistory(h);
      const s = await invoke<StorageInfo>("downloader_storage_info");
      setStorageInfo(s);
    } catch { /* ignore */ }
  }, []);

  useEffect(() => {
    if (pageTab === "history") loadHistory();
  }, [pageTab, loadHistory]);

  const handleSearch = useCallback(async () => {
    const q = query.trim();
    if (!q) return;
    setSearching(true);
    try {
      let res: SearchResult[];
      if (urlMode || q.startsWith("http://") || q.startsWith("https://")) {
        res = await invoke<SearchResult[]>("downloader_search_url", { url: q });
      } else {
        res = await invoke<SearchResult[]>("downloader_search", {
          query: q,
          service,
          maxResults: 20,
        });
      }
      setResults(res);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setSearching(false);
    }
  }, [query, service, urlMode, notify]);

  const handleDownload = useCallback(
    async (result: SearchResult) => {
      try {
        const isVideo = quality === "best_video" || quality === "standard_video";
        const fmt = isVideo ? "mp4" : quality === "lossless" ? "flac" : quality === "high" ? "mp3" : "m4a";
        const jobId = await invoke<string>("downloader_enqueue", { result, quality });
        setJobs((prev) => [
          {
            id: jobId,
            title: result.title,
            artist: result.artist,
            album: result.album,
            thumbnail: result.thumbnail,
            url: result.url,
            service: result.service,
            quality,
            mode: isVideo ? "video" : "audio",
            status: "queued",
            progress: 0,
            format: fmt,
          },
          ...prev,
        ]);
        notify(`${t("Downloading")}: ${result.title}`);
      } catch (e) {
        notify(String(e), true);
      }
    },
    [quality, notify],
  );

  const handleInit = useCallback(async () => {
    setInitializing(true);
    try {
      await invoke("downloader_init");
      setReady(true);
      notify(t("Downloader ready"));
    } catch (e) {
      notify(String(e), true);
    } finally {
      setInitializing(false);
    }
  }, [notify]);

  const clearFinished = useCallback(async () => {
    await invoke("downloader_clear_finished").catch(() => {});
    setJobs((prev) => prev.filter((j) => j.status !== "done" && j.status !== "failed"));
  }, []);

  const handleRetry = useCallback(async (jobId: string) => {
    try {
      const newId = await invoke<string | null>("downloader_retry", { jobId });
      if (newId) {
        const updated = await invoke<DownloadJob[]>("downloader_list_jobs");
        setJobs(updated);
        notify(t("Retrying download…"));
      }
    } catch (e) {
      notify(String(e), true);
    }
  }, [notify]);

  const handleReveal = useCallback(async (path: string) => {
    await invoke("downloader_reveal", { path }).catch(() => {});
  }, []);

  const handleChooseDir = useCallback(async () => {
    try {
      const dir = await invoke<string | null>("downloader_choose_dir");
      if (dir) {
        setDownloadDir(dir);
        notify(`${t("Download folder")}: ${dir}`);
      }
    } catch (e) {
      notify(String(e), true);
    }
  }, [notify]);

  const handleClearHistory = useCallback(async () => {
    await invoke("downloader_clear_history").catch(() => {});
    setHistory([]);
  }, []);

  const handleDeleteHistory = useCallback(async (entryId: string) => {
    await invoke("downloader_delete_history", { entryId }).catch(() => {});
    setHistory((prev) => prev.filter((e) => e.id !== entryId));
  }, []);

  const activeService = getServiceMeta(service);
  const hasFinished = jobs.some((j) => j.status === "done" || j.status === "failed");
  const doneCount = jobs.filter((j) => j.status === "done").length;
  const activeCount = jobs.filter(
    (j) => j.status === "downloading" || j.status === "converting" || j.status === "queued",
  ).length;

  // ── Setup screen ──
  if (ready === false) {
    return (
      <div className="dl-page">
        <div className="dl-setup">
          <div className="dl-setup-icon">
            <Download size={48} />
          </div>
          <h2>{t("Music Downloader")}</h2>
          <p>{t("Download high-quality music from YouTube, Spotify, Apple Music, Tidal, Qobuz, Deezer and more.")}</p>
          <p className="dl-setup-detail">
            {t("First-time setup: install the audio engine (yt-dlp + ffmpeg). This takes about 30 seconds.")}
          </p>
          <div className="dl-setup-services">
            {SERVICES.slice(0, 9).map((s) => (
              <span key={s.id} className="dl-setup-service-badge">
                <ServiceIcon service={s.id} size={22} />
              </span>
            ))}
          </div>
          <button className="dl-setup-button" onClick={handleInit} disabled={initializing}>
            {initializing ? (
              <><Loader2 size={18} className="spin" />{t("Installing…")}</>
            ) : (
              <><Download size={18} />{t("Install & Start")}</>
            )}
          </button>
        </div>
      </div>
    );
  }

  if (ready === null) {
    return (
      <div className="dl-page">
        <div className="dl-loading"><Loader2 size={32} className="spin" /></div>
      </div>
    );
  }

  return (
    <div className="dl-page">
      {/* ─── Header ─── */}
      <header className="dl-header">
        <div className="dl-header-row">
          <div className="dl-header-title">
            <Download size={22} />
            <h2>{t("Music Downloader")}</h2>
          </div>
          <div className="dl-header-actions">
            <div className="dl-page-tabs">
              <button
                className={`dl-tab ${pageTab === "download" ? "active" : ""}`}
                onClick={() => setPageTab("download")}
              >
                <Download size={14} />
                <span>{t("Downloads")}</span>
              </button>
              <button
                className={`dl-tab ${pageTab === "history" ? "active" : ""}`}
                onClick={() => setPageTab("history")}
              >
                <History size={14} />
                <span>{t("History")}</span>
              </button>
            </div>
            <button className="dl-folder-btn" onClick={handleChooseDir} title={t("Download folder")}>
              <FolderOpen size={15} />
              <span className="dl-folder-path">{downloadDir.split("/").pop() || "downloads"}</span>
            </button>
          </div>
        </div>

        {pageTab === "download" && (
          <>
            {/* Mode toggle: Music / Video */}
            <div className="dl-mode-toggle">
              <button
                className={`dl-mode-btn ${mode === "music" ? "active" : ""}`}
                onClick={() => setMode("music")}
              >
                <Music size={15} />
                <span>{t("Music")}</span>
              </button>
              <button
                className={`dl-mode-btn ${mode === "video" ? "active" : ""}`}
                onClick={() => setMode("video")}
              >
                <Video size={15} />
                <span>{t("Video")}</span>
              </button>
            </div>

            {/* Service pills */}
            <div className="dl-header-badges">
              {serviceList.map((s) => (
                <button
                  key={s.id}
                  className={`dl-service-pill ${s.id === service ? "active" : ""}`}
                  style={{ "--svc-color": s.color } as React.CSSProperties}
                  onClick={() => setService(s.id)}
                >
                  <ServiceIcon service={s.id} size={14} />
                  <span>{s.label}</span>
                </button>
              ))}
            </div>
          </>
        )}
      </header>

      {/* ─── History Tab ─── */}
      {pageTab === "history" ? (
        <div className="dl-content">
          {/* Storage Info */}
          {storageInfo && (
            <div className="dl-storage-info">
              <HardDrive size={16} />
              <span className="dl-storage-stat">{storageInfo.total_files} files</span>
              <span className="dl-storage-stat">{storageInfo.total_size_human}</span>
              <span className="dl-storage-path" title={storageInfo.download_dir}>
                <FolderOpen size={13} />
                {storageInfo.download_dir}
              </span>
            </div>
          )}
          {history.length > 0 && (
            <div className="dl-history-header">
              <h3>{t("History")} <em>{history.length}</em></h3>
              <button className="dl-clear-btn" onClick={handleClearHistory}>
                <Trash2 size={14} />
                {t("Clear")}
              </button>
            </div>
          )}
          <div className="dl-history-list">
            <AnimatePresence>
              {history.map((entry) => (
                <HistoryCard
                  key={entry.id}
                  entry={entry}
                  onReveal={handleReveal}
                  onDelete={handleDeleteHistory}
                />
              ))}
            </AnimatePresence>
          </div>
          {history.length === 0 && (
            <div className="dl-empty">
              <div className="dl-empty-icon"><History size={40} /></div>
              <h3>{t("No download history yet")}</h3>
              <p>{t("Your completed downloads will appear here")}</p>
            </div>
          )}
        </div>
      ) : (
        <>
          {/* ─── Search Bar ─── */}
          <div className="dl-search-row">
            <div className="dl-dropdown" data-open={serviceOpen}>
              <button
                className="dl-dropdown-trigger"
                onClick={() => { setServiceOpen(!serviceOpen); setQualityOpen(false); }}
                style={{ "--svc-color": activeService.color } as React.CSSProperties}
              >
                <ServiceIcon service={service} size={18} />
                <span>{activeService.label}</span>
                <ChevronDown size={14} />
              </button>
              {serviceOpen && (
                <div className="dl-dropdown-menu dl-service-menu">
                  {mode === "video" && <div className="dl-dropdown-label">{t("Video")}</div>}
                  {(mode === "video" ? VIDEO_SERVICES : []).map((s) => (
                    <button
                      key={s.id}
                      className={`dl-dropdown-item ${s.id === service ? "active" : ""}`}
                      onClick={() => { setService(s.id); setServiceOpen(false); }}
                    >
                      <ServiceIcon service={s.id} size={16} />
                      <span>{s.label}</span>
                      <small>{s.maxQuality}</small>
                    </button>
                  ))}
                  {mode === "video" && <div className="dl-dropdown-label">{t("Music")}</div>}
                  {(mode === "video" ? MUSIC_SERVICES.slice(0, 2) : MUSIC_SERVICES).map((s) => (
                    <button
                      key={s.id}
                      className={`dl-dropdown-item ${s.id === service ? "active" : ""}`}
                      onClick={() => { setService(s.id); setServiceOpen(false); }}
                    >
                      <ServiceIcon service={s.id} size={16} />
                      <span>{s.label}</span>
                      <small>{s.maxQuality}</small>
                    </button>
                  ))}
                </div>
              )}
            </div>

            <div className="dl-search-box">
              {urlMode ? <Link2 size={17} /> : <Search size={17} />}
              <input
                ref={inputRef}
                type="text"
                placeholder={
                  urlMode
                    ? t("Paste a URL from any streaming service…")
                    : mode === "video"
                      ? t("Search videos or paste URL…")
                      : t("Search for songs, artists, albums…")
                }
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); handleSearch(); } }}
              />
              {query && (
                <button className="dl-search-clear" onClick={() => { setQuery(""); setResults([]); }}>
                  <X size={14} />
                </button>
              )}
              <button
                className={`dl-url-toggle ${urlMode ? "active" : ""}`}
                onClick={() => setUrlMode(!urlMode)}
                title={urlMode ? t("Search mode") : t("URL mode")}
              >
                {urlMode ? <Search size={15} /> : <Link2 size={15} />}
              </button>
            </div>

            <div className="dl-dropdown" data-open={qualityOpen}>
              <button
                className="dl-dropdown-trigger dl-quality-trigger"
                onClick={() => { setQualityOpen(!qualityOpen); setServiceOpen(false); }}
              >
                {mode === "video" ? <Film size={15} /> : <Music size={15} />}
                <span>{qualities.find((q) => q.value === quality)?.label}</span>
                <ChevronDown size={14} />
              </button>
              {qualityOpen && (
                <div className="dl-dropdown-menu dl-quality-menu">
                  {qualities.map((q) => (
                    <button
                      key={q.value}
                      className={`dl-dropdown-item ${q.value === quality ? "active" : ""}`}
                      onClick={() => { setQuality(q.value); setQualityOpen(false); }}
                    >
                      <span>{q.label}</span>
                      <small>{q.detail}</small>
                    </button>
                  ))}
                </div>
              )}
            </div>

            <button className="dl-search-button" onClick={handleSearch} disabled={searching || !query.trim()}>
              {searching ? <Loader2 size={18} className="spin" /> : <Search size={18} />}
              <span>{t("Search")}</span>
            </button>
          </div>

          {(serviceOpen || qualityOpen) && (
            <div className="dl-dropdown-backdrop" onClick={() => { setServiceOpen(false); setQualityOpen(false); }} />
          )}

          <div className="dl-content">
            {/* Stats Bar */}
            {jobs.length > 0 && (
              <div className="dl-stats-bar">
                {activeCount > 0 && (
                  <span className="dl-stat dl-stat-active">
                    <Loader2 size={13} className="spin" /> {activeCount} {t("active")}
                  </span>
                )}
                {doneCount > 0 && (
                  <span className="dl-stat dl-stat-done">
                    <CheckCircle2 size={13} /> {doneCount} {t("completed")}
                  </span>
                )}
                <span className="dl-stat dl-stat-folder" title={downloadDir}>
                  <FolderOpen size={13} /> {downloadDir.split("/").pop() || "downloads"}
                </span>
              </div>
            )}

            {/* Search Results */}
            {results.length > 0 && (
              <section className="dl-results">
                <h3>{t("Results")} <em>{results.length}</em></h3>
                <div className="dl-results-list">
                  <AnimatePresence>
                    {results.map((r, i) => (
                      <motion.article
                        key={r.id + r.url}
                        className="dl-result-card"
                        initial={{ opacity: 0, y: 12 }}
                        animate={{ opacity: 1, y: 0 }}
                        exit={{ opacity: 0, y: -8 }}
                        transition={{ delay: i * 0.03, duration: 0.2 }}
                      >
                        <div className="dl-result-thumb">
                          {r.thumbnail ? (
                            <img src={r.thumbnail} alt="" loading="lazy" />
                          ) : (
                            <div className="dl-result-thumb-placeholder">
                              {mode === "video" ? <Video size={24} /> : <Music size={24} />}
                            </div>
                          )}
                          <span className="dl-result-service-badge" style={{ "--svc-color": getServiceMeta(r.service).color } as React.CSSProperties}>
                            <ServiceIcon service={r.service} size={12} />
                          </span>
                        </div>
                        <div className="dl-result-info">
                          <strong>{r.title}</strong>
                          <span>{r.artist}</span>
                          {r.album && <small>{r.album}</small>}
                        </div>
                        <span className="dl-result-duration">
                          <Clock size={13} /> {formatDuration(r.duration_secs)}
                        </span>
                        <button className="dl-result-download" onClick={() => handleDownload(r)} title={t("Download")}>
                          <Download size={16} />
                        </button>
                      </motion.article>
                    ))}
                  </AnimatePresence>
                </div>
              </section>
            )}

            {/* Download Queue */}
            {jobs.length > 0 && (
              <section className="dl-queue">
                <div className="dl-queue-header">
                  <h3>{t("Downloads")} <em>{jobs.length}</em></h3>
                  {hasFinished && (
                    <button className="dl-clear-btn" onClick={clearFinished}>
                      <Trash2 size={14} /> {t("Clear finished")}
                    </button>
                  )}
                </div>
                <div className="dl-queue-list">
                  <AnimatePresence>
                    {jobs.map((job) => (
                      <DownloadJobCard key={job.id} job={job} onRetry={handleRetry} onReveal={handleReveal} />
                    ))}
                  </AnimatePresence>
                </div>
              </section>
            )}

            {/* Empty State */}
            {results.length === 0 && jobs.length === 0 && (
              <div className="dl-empty">
                <div className="dl-empty-icon">
                  {mode === "video" ? <Video size={40} /> : <Download size={40} />}
                </div>
                <h3>
                  {mode === "video"
                    ? t("Search videos or paste a URL to download")
                    : t("Search for music to download")}
                </h3>
                <p>
                  {t("Search by song name, artist, or paste a URL from any streaming service. Choose your quality and hit download.")}
                </p>
                <div className="dl-empty-services">
                  {(mode === "video" ? VIDEO_SERVICES : MUSIC_SERVICES).map((s) => (
                    <button
                      key={s.id}
                      className="dl-empty-service"
                      onClick={() => { setService(s.id); inputRef.current?.focus(); }}
                    >
                      <ServiceIcon service={s.id} size={28} />
                      <span>{s.label}</span>
                      <small>{s.maxQuality}</small>
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        </>
      )}
    </div>
  );
}

/** Download job card with progress ring, retry, and reveal. */
function DownloadJobCard({
  job,
  onRetry,
  onReveal,
}: {
  job: DownloadJob;
  onRetry: (id: string) => void;
  onReveal: (path: string) => void;
}) {
  const meta = getServiceMeta(job.service);
  const pct = Math.round(job.progress * 100);
  const isDone = job.status === "done";
  const isFailed = job.status === "failed";
  const isActive = job.status === "downloading" || job.status === "converting";
  const isVideo = job.mode === "video";

  const qualityLabel =
    job.quality === "lossless" ? "Lossless"
    : job.quality === "high" ? "320kbps"
    : job.quality === "best_video" ? "Best"
    : job.quality === "standard_video" ? "720p"
    : "256kbps";

  return (
    <motion.article
      className={`dl-job-card ${isDone ? "done" : ""} ${isFailed ? "failed" : ""}`}
      initial={{ opacity: 0, x: -20 }}
      animate={{ opacity: 1, x: 0 }}
      exit={{ opacity: 0, x: 20 }}
      layout
    >
      <div className="dl-job-thumb">
        {job.thumbnail ? (
          <img src={job.thumbnail} alt="" />
        ) : (
          <div className="dl-job-thumb-placeholder">
            {isVideo ? <Video size={20} /> : <Music size={20} />}
          </div>
        )}
        <span className="dl-job-service-badge" style={{ "--svc-color": meta.color } as React.CSSProperties}>
          <ServiceIcon service={job.service} size={10} />
        </span>
      </div>
      <div className="dl-job-info">
        <strong>{job.title}</strong>
        <span>{job.artist}</span>
        <div className="dl-job-meta">
          <span className="dl-job-format">{job.format?.toUpperCase()}</span>
          <span className="dl-job-quality-label">{qualityLabel}</span>
          {isVideo && <Film size={11} style={{ opacity: 0.5 }} />}
        </div>
      </div>
      <div className="dl-job-actions">
        {isDone && job.output_path && (
          <button className="dl-action-btn dl-action-reveal" onClick={() => onReveal(job.output_path!)} title={t("Show in folder")}>
            <FolderOpen size={14} />
          </button>
        )}
        {isFailed && (
          <button className="dl-action-btn dl-action-retry" onClick={() => onRetry(job.id)} title={t("Retry")}>
            <RefreshCw size={14} />
          </button>
        )}
      </div>
      <div className="dl-job-status">
        {isDone ? (
          <span className="dl-status-done"><CheckCircle2 size={18} /></span>
        ) : isFailed ? (
          <span className="dl-status-failed" title={job.error}><XCircle size={18} /></span>
        ) : isActive ? (
          <div className="dl-progress-ring">
            <svg viewBox="0 0 36 36" className="dl-ring-svg">
              <circle cx="18" cy="18" r="15" className="dl-ring-bg" />
              <circle cx="18" cy="18" r="15" className="dl-ring-fill" style={{ "--pct": `${pct}`, "--svc-color": meta.color } as React.CSSProperties} />
            </svg>
            <span className="dl-ring-label">{pct}%</span>
          </div>
        ) : (
          <span className="dl-status-queued"><Clock size={16} /></span>
        )}
      </div>
    </motion.article>
  );
}

/** History card — shows past completed download with file info. */
function HistoryCard({
  entry,
  onReveal,
  onDelete,
}: {
  entry: HistoryEntry;
  onReveal: (path: string) => void;
  onDelete: (id: string) => void;
}) {
  const meta = getServiceMeta(entry.service);
  return (
    <motion.article
      className="dl-history-card"
      initial={{ opacity: 0, y: 8 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: -8 }}
      layout
    >
      <div className="dl-history-icon" style={{ "--svc-color": meta.color } as React.CSSProperties}>
        <ServiceIcon service={entry.service} size={18} />
      </div>
      <div className="dl-history-info">
        <strong>{entry.title}</strong>
        <span>{entry.artist}{entry.album ? ` · ${entry.album}` : ""}</span>
        <div className="dl-history-meta">
          <span className="dl-job-format">{entry.format.toUpperCase()}</span>
          <span>{formatFileSize(entry.file_size)}</span>
          <span>{formatRelativeTime(entry.downloaded_at)}</span>
        </div>
      </div>
      <div className="dl-job-actions">
        <button className="dl-action-btn dl-action-reveal" onClick={() => onReveal(entry.file_path)} title={t("Show in folder")}>
          <FolderOpen size={14} />
        </button>
        <button className="dl-action-btn dl-action-delete" onClick={() => onDelete(entry.id)} title={t("Delete")}>
          <X size={14} />
        </button>
      </div>
    </motion.article>
  );
}
