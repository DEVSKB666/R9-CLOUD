/**
 * Downloads page — search and download high-quality music from streaming services.
 *
 * Design: glassmorphic cards, branded service icons, real-time progress,
 * integrated with R9-CLOUD Night Session palette.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  CheckCircle2,
  ChevronDown,
  Clock,
  Download,
  FolderOpen,
  Link2,
  Loader2,
  Music,
  RefreshCw,
  Search,
  Trash2,
  X,
  XCircle,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { t } from "../../lib/i18n";
import { ServiceIcon } from "./ServiceIcons";
import {
  formatDuration,
  getServiceMeta,
  SERVICES,
  type DownloadJob,
  type DownloadQuality,
  type ProgressEvent,
  type SearchResult,
  type StreamingService,
} from "./types";
import "./downloads.css";

/** Quality options shown in the selector. */
const QUALITIES: { value: DownloadQuality; label: string; detail: string }[] = [
  { value: "lossless", label: "Lossless", detail: "FLAC / ALAC" },
  { value: "high", label: "High", detail: "MP3 320kbps" },
  { value: "standard", label: "Standard", detail: "AAC 256kbps" },
];

export default function DownloadsPage({ notify }: { notify: (msg: string, error?: boolean) => void }) {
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
  const [downloadDir, setDownloadDir] = useState<string>("");
  const inputRef = useRef<HTMLInputElement>(null);

  // Check if downloader is ready on mount.
  useEffect(() => {
    invoke<{ ready: boolean }>("downloader_status")
      .then((s) => setReady(s.ready))
      .catch(() => setReady(false));
    invoke<string>("downloader_get_dir")
      .then(setDownloadDir)
      .catch(() => {});
  }, []);

  // Listen to progress events.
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
    return () => {
      unlisten.then((f) => f());
    };
  }, []);

  // Load existing jobs on mount.
  useEffect(() => {
    invoke<DownloadJob[]>("downloader_list_jobs")
      .then(setJobs)
      .catch(() => {});
  }, []);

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
        const jobId = await invoke<string>("downloader_enqueue", {
          result,
          quality,
        });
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
            status: "queued",
            progress: 0,
            format: quality === "lossless" ? "flac" : quality === "high" ? "mp3" : "m4a",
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

  const handleRetry = useCallback(
    async (jobId: string) => {
      try {
        const newId = await invoke<string | null>("downloader_retry", { jobId });
        if (newId) {
          // Refresh job list to show the retried job.
          const updated = await invoke<DownloadJob[]>("downloader_list_jobs");
          setJobs(updated);
          notify(t("Retrying download…"));
        }
      } catch (e) {
        notify(String(e), true);
      }
    },
    [notify],
  );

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

  const activeService = getServiceMeta(service);
  const hasFinished = jobs.some((j) => j.status === "done" || j.status === "failed");
  const doneCount = jobs.filter((j) => j.status === "done").length;
  const activeCount = jobs.filter(
    (j) => j.status === "downloading" || j.status === "converting" || j.status === "queued",
  ).length;

  // Setup screen if binaries aren't ready.
  if (ready === false) {
    return (
      <div className="dl-page">
        <div className="dl-setup">
          <div className="dl-setup-icon">
            <Download size={48} />
          </div>
          <h2>{t("Music Downloader")}</h2>
          <p>
            {t(
              "Download high-quality music from YouTube, Spotify, Apple Music, Tidal, Qobuz, Deezer and more.",
            )}
          </p>
          <p className="dl-setup-detail">
            {t(
              "First-time setup: install the audio engine (yt-dlp + ffmpeg). This takes about 30 seconds.",
            )}
          </p>
          <div className="dl-setup-services">
            {SERVICES.slice(0, 6).map((s) => (
              <span key={s.id} className="dl-setup-service-badge">
                <ServiceIcon service={s.id} size={22} />
              </span>
            ))}
          </div>
          <button className="dl-setup-button" onClick={handleInit} disabled={initializing}>
            {initializing ? (
              <>
                <Loader2 size={18} className="spin" />
                {t("Installing…")}
              </>
            ) : (
              <>
                <Download size={18} />
                {t("Install & Start")}
              </>
            )}
          </button>
        </div>
      </div>
    );
  }

  if (ready === null) {
    return (
      <div className="dl-page">
        <div className="dl-loading">
          <Loader2 size={32} className="spin" />
        </div>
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
          <button className="dl-folder-btn" onClick={handleChooseDir} title={t("Download folder")}>
            <FolderOpen size={15} />
            <span className="dl-folder-path">{downloadDir.split("/").pop() || "downloads"}</span>
          </button>
        </div>
        <div className="dl-header-badges">
          {SERVICES.map((s) => (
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
      </header>

      {/* ─── Search Bar ─── */}
      <div className="dl-search-row">
        {/* Service selector */}
        <div className="dl-dropdown" data-open={serviceOpen}>
          <button
            className="dl-dropdown-trigger"
            onClick={() => {
              setServiceOpen(!serviceOpen);
              setQualityOpen(false);
            }}
            style={{ "--svc-color": activeService.color } as React.CSSProperties}
          >
            <ServiceIcon service={service} size={18} />
            <span>{activeService.label}</span>
            <ChevronDown size={14} />
          </button>
          {serviceOpen && (
            <div className="dl-dropdown-menu">
              {SERVICES.map((s) => (
                <button
                  key={s.id}
                  className={`dl-dropdown-item ${s.id === service ? "active" : ""}`}
                  onClick={() => {
                    setService(s.id);
                    setServiceOpen(false);
                  }}
                >
                  <ServiceIcon service={s.id} size={16} />
                  <span>{s.label}</span>
                  <small>{s.maxQuality}</small>
                </button>
              ))}
            </div>
          )}
        </div>

        {/* Search input */}
        <div className="dl-search-box">
          {urlMode ? <Link2 size={17} /> : <Search size={17} />}
          <input
            ref={inputRef}
            type="text"
            placeholder={
              urlMode
                ? t("Paste a URL from any streaming service…")
                : t("Search for songs, artists, albums…")
            }
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                handleSearch();
              }
            }}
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

        {/* Quality selector */}
        <div className="dl-dropdown" data-open={qualityOpen}>
          <button
            className="dl-dropdown-trigger dl-quality-trigger"
            onClick={() => {
              setQualityOpen(!qualityOpen);
              setServiceOpen(false);
            }}
          >
            <Music size={15} />
            <span>{QUALITIES.find((q) => q.value === quality)?.label}</span>
            <ChevronDown size={14} />
          </button>
          {qualityOpen && (
            <div className="dl-dropdown-menu dl-quality-menu">
              {QUALITIES.map((q) => (
                <button
                  key={q.value}
                  className={`dl-dropdown-item ${q.value === quality ? "active" : ""}`}
                  onClick={() => {
                    setQuality(q.value);
                    setQualityOpen(false);
                  }}
                >
                  <span>{q.label}</span>
                  <small>{q.detail}</small>
                </button>
              ))}
            </div>
          )}
        </div>

        <button
          className="dl-search-button"
          onClick={handleSearch}
          disabled={searching || !query.trim()}
        >
          {searching ? <Loader2 size={18} className="spin" /> : <Search size={18} />}
          <span>{t("Search")}</span>
        </button>
      </div>

      {/* Click-outside handler for dropdowns */}
      {(serviceOpen || qualityOpen) && (
        <div
          className="dl-dropdown-backdrop"
          onClick={() => { setServiceOpen(false); setQualityOpen(false); }}
        />
      )}

      <div className="dl-content">
        {/* ─── Stats Bar ─── */}
        {jobs.length > 0 && (
          <div className="dl-stats-bar">
            {activeCount > 0 && (
              <span className="dl-stat dl-stat-active">
                <Loader2 size={13} className="spin" />
                {activeCount} {t("active")}
              </span>
            )}
            {doneCount > 0 && (
              <span className="dl-stat dl-stat-done">
                <CheckCircle2 size={13} />
                {doneCount} {t("completed")}
              </span>
            )}
            <span className="dl-stat dl-stat-folder" title={downloadDir}>
              <FolderOpen size={13} />
              {downloadDir.split("/").pop() || "downloads"}
            </span>
          </div>
        )}

        {/* ─── Search Results ─── */}
        {results.length > 0 && (
          <section className="dl-results">
            <h3>
              {t("Results")} <em>{results.length}</em>
            </h3>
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
                          <Music size={24} />
                        </div>
                      )}
                      <span
                        className="dl-result-service-badge"
                        style={
                          {
                            "--svc-color": getServiceMeta(r.service).color,
                          } as React.CSSProperties
                        }
                      >
                        <ServiceIcon service={r.service} size={12} />
                      </span>
                    </div>
                    <div className="dl-result-info">
                      <strong>{r.title}</strong>
                      <span>{r.artist}</span>
                      {r.album && <small>{r.album}</small>}
                    </div>
                    <span className="dl-result-duration">
                      <Clock size={13} />
                      {formatDuration(r.duration_secs)}
                    </span>
                    <button
                      className="dl-result-download"
                      onClick={() => handleDownload(r)}
                      title={t("Download")}
                    >
                      <Download size={16} />
                    </button>
                  </motion.article>
                ))}
              </AnimatePresence>
            </div>
          </section>
        )}

        {/* ─── Download Queue ─── */}
        {jobs.length > 0 && (
          <section className="dl-queue">
            <div className="dl-queue-header">
              <h3>
                {t("Downloads")} <em>{jobs.length}</em>
              </h3>
              {hasFinished && (
                <button className="dl-clear-btn" onClick={clearFinished}>
                  <Trash2 size={14} />
                  {t("Clear finished")}
                </button>
              )}
            </div>
            <div className="dl-queue-list">
              <AnimatePresence>
                {jobs.map((job) => (
                  <DownloadJobCard
                    key={job.id}
                    job={job}
                    onRetry={handleRetry}
                    onReveal={handleReveal}
                  />
                ))}
              </AnimatePresence>
            </div>
          </section>
        )}

        {/* ─── Empty State ─── */}
        {results.length === 0 && jobs.length === 0 && (
          <div className="dl-empty">
            <div className="dl-empty-icon">
              <Download size={40} />
            </div>
            <h3>{t("Search for music to download")}</h3>
            <p>
              {t(
                "Search by song name, artist, or paste a URL from any streaming service. Choose your quality and hit download.",
              )}
            </p>
            <div className="dl-empty-services">
              {SERVICES.map((s) => (
                <button
                  key={s.id}
                  className="dl-empty-service"
                  onClick={() => {
                    setService(s.id);
                    inputRef.current?.focus();
                  }}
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
    </div>
  );
}

/** Individual download job card with progress, retry, and reveal. */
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
            <Music size={20} />
          </div>
        )}
        <span
          className="dl-job-service-badge"
          style={{ "--svc-color": meta.color } as React.CSSProperties}
        >
          <ServiceIcon service={job.service} size={10} />
        </span>
      </div>
      <div className="dl-job-info">
        <strong>{job.title}</strong>
        <span>{job.artist}</span>
        <div className="dl-job-meta">
          <span className="dl-job-format">{job.format?.toUpperCase()}</span>
          <span className="dl-job-quality-label">
            {job.quality === "lossless" ? "Lossless" : job.quality === "high" ? "320kbps" : "256kbps"}
          </span>
        </div>
      </div>
      <div className="dl-job-actions">
        {isDone && job.output_path && (
          <button
            className="dl-action-btn dl-action-reveal"
            onClick={() => onReveal(job.output_path!)}
            title={t("Show in folder")}
          >
            <FolderOpen size={14} />
          </button>
        )}
        {isFailed && (
          <button
            className="dl-action-btn dl-action-retry"
            onClick={() => onRetry(job.id)}
            title={t("Retry")}
          >
            <RefreshCw size={14} />
          </button>
        )}
      </div>
      <div className="dl-job-status">
        {isDone ? (
          <span className="dl-status-done">
            <CheckCircle2 size={18} />
          </span>
        ) : isFailed ? (
          <span className="dl-status-failed" title={job.error}>
            <XCircle size={18} />
          </span>
        ) : isActive ? (
          <div className="dl-progress-ring">
            <svg viewBox="0 0 36 36" className="dl-ring-svg">
              <circle cx="18" cy="18" r="15" className="dl-ring-bg" />
              <circle
                cx="18"
                cy="18"
                r="15"
                className="dl-ring-fill"
                style={
                  {
                    "--pct": `${pct}`,
                    "--svc-color": meta.color,
                  } as React.CSSProperties
                }
              />
            </svg>
            <span className="dl-ring-label">{pct}%</span>
          </div>
        ) : (
          <span className="dl-status-queued">
            <Clock size={16} />
          </span>
        )}
      </div>
    </motion.article>
  );
}
