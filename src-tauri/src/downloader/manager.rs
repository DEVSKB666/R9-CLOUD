//! Download manager — queue, concurrency, progress events, history, storage.

use crate::downloader::types::*;
use crate::downloader::ytdlp;
use anyhow::Result;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::Emitter;
use tokio::sync::{mpsc, Mutex, RwLock};

/// Maximum concurrent downloads.
const MAX_CONCURRENT: usize = 3;

/// Central download manager shared via Tauri state.
pub struct DownloadManager {
    /// App data directory for storing binaries and downloads.
    pub app_data: PathBuf,
    /// User-configured download directory.
    pub download_dir: RwLock<PathBuf>,
    /// All known jobs (keyed by job id).
    jobs: RwLock<HashMap<String, DownloadJob>>,
    /// Queue of job IDs waiting to start.
    queue: Mutex<Vec<String>>,
    /// Currently running download count.
    active: Mutex<usize>,
    /// Cached path to yt-dlp binary (set after first ensure).
    ytdlp_bin: Mutex<Option<PathBuf>>,
    /// Cached path to ffmpeg binary.
    ffmpeg_bin: Mutex<Option<PathBuf>>,
}

impl DownloadManager {
    pub fn new(app_data: PathBuf) -> Self {
        let download_dir = app_data.join("downloads");
        Self {
            app_data,
            download_dir: RwLock::new(download_dir),
            jobs: RwLock::new(HashMap::new()),
            queue: Mutex::new(Vec::new()),
            active: Mutex::new(0),
            ytdlp_bin: Mutex::new(None),
            ffmpeg_bin: Mutex::new(None),
        }
    }

    /// Set a custom download directory.
    pub async fn set_download_dir(&self, dir: PathBuf) {
        *self.download_dir.write().await = dir;
    }

    /// Get or install the yt-dlp binary.
    pub async fn ytdlp_binary(&self) -> Result<PathBuf> {
        let mut cached = self.ytdlp_bin.lock().await;
        if let Some(ref p) = *cached {
            return Ok(p.clone());
        }
        let p = ytdlp::ensure_ytdlp(&self.app_data).await?;
        *cached = Some(p.clone());
        Ok(p)
    }

    /// Get or install ffmpeg.
    pub async fn ffmpeg_binary(&self) -> Result<PathBuf> {
        let mut cached = self.ffmpeg_bin.lock().await;
        if let Some(ref p) = *cached {
            return Ok(p.clone());
        }
        let p = ytdlp::ensure_ffmpeg(&self.app_data).await?;
        *cached = Some(p.clone());
        Ok(p)
    }

    /// Search for tracks.
    pub async fn search(
        &self,
        query: &str,
        service: Service,
        max_results: usize,
    ) -> Result<Vec<SearchResult>> {
        let bin = self.ytdlp_binary().await?;
        ytdlp::search(&bin, query, service, max_results).await
    }

    /// Enqueue a new download job. Returns the job ID.
    pub async fn enqueue(
        &self,
        result: &SearchResult,
        quality: Quality,
    ) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let job = DownloadJob {
            id: id.clone(),
            title: result.title.clone(),
            artist: result.artist.clone(),
            album: result.album.clone(),
            thumbnail: result.thumbnail.clone(),
            url: result.url.clone(),
            service: result.service,
            quality,
            mode: quality.mode(),
            status: DownloadStatus::Queued,
            progress: 0.0,
            output_path: None,
            cover_path: None,
            error: None,
            format: Some(ytdlp::format_extension(quality).into()),
        };
        self.jobs.write().await.insert(id.clone(), job);
        self.queue.lock().await.push(id.clone());
        id
    }

    /// Try to dequeue one job. Returns `None` if the queue is empty or the
    /// concurrency limit is reached.
    async fn try_dequeue(&self) -> Option<String> {
        let active_count = *self.active.lock().await;
        if active_count >= MAX_CONCURRENT {
            return None;
        }
        let mut queue = self.queue.lock().await;
        let id = queue.first().cloned();
        if let Some(ref id) = id {
            queue.retain(|i| i != id);
        }
        drop(queue);
        if id.is_some() {
            *self.active.lock().await += 1;
        }
        id
    }

    /// Process the queue — called after enqueue. Starts downloads up to the
    /// concurrency limit. Each finished download spawns another `pump` call.
    pub fn pump(self: &Arc<Self>, app: tauri::AppHandle) {
        let mgr = Arc::clone(self);
        let app = app.clone();
        tokio::spawn(async move {
            while let Some(job_id) = mgr.try_dequeue().await {
                let mgr2 = Arc::clone(&mgr);
                let app2 = app.clone();
                tokio::spawn(async move {
                    mgr2.run_download(&job_id, &app2).await;
                    *mgr2.active.lock().await -= 1;
                    mgr2.pump(app2);
                });
            }
        });
    }

    /// Execute a single download job.
    async fn run_download(&self, job_id: &str, app: &tauri::AppHandle) {
        // Update status to Downloading.
        let (url, quality, service) = {
            let mut jobs = self.jobs.write().await;
            let Some(job) = jobs.get_mut(job_id) else {
                return;
            };
            job.status = DownloadStatus::Downloading;
            self.emit_progress(app, job);
            (job.url.clone(), job.quality, job.service)
        };

        // Resolve URL for music streaming services (Spotify → YouTube via Odesli).
        let resolved_url = if service.is_music_platform()
            && !matches!(
                service,
                Service::Youtube
                    | Service::YoutubeMusic
                    | Service::Soundcloud
                    | Service::Bandcamp
            )
        {
            match ytdlp::resolve_url(&url).await {
                Ok((resolved, _thumb)) => {
                    tracing::info!(%url, %resolved, "Resolved streaming URL");
                    resolved
                }
                Err(e) => {
                    tracing::warn!(%url, %e, "URL resolution failed, using original");
                    url.clone()
                }
            }
        } else {
            url.clone()
        };

        let ytdlp_bin = match self.ytdlp_binary().await {
            Ok(p) => p,
            Err(e) => {
                self.fail_job(job_id, app, &format!("Failed to get yt-dlp: {e}"))
                    .await;
                return;
            }
        };

        let ffmpeg_bin = match self.ffmpeg_binary().await {
            Ok(p) => p,
            Err(e) => {
                self.fail_job(job_id, app, &format!("Failed to get ffmpeg: {e}"))
                    .await;
                return;
            }
        };

        let download_dir = self.download_dir.read().await.clone();

        let (progress_tx, mut progress_rx) = mpsc::channel::<(f64, String)>(64);
        let app2 = app.clone();
        let jid2 = job_id.to_string();

        let progress_forwarder = tokio::spawn(async move {
            while let Some((pct, _line)) = progress_rx.recv().await {
                let _ = app2.emit(
                    "downloader:progress",
                    ProgressEvent {
                        job_id: jid2.clone(),
                        status: DownloadStatus::Downloading,
                        progress: pct,
                        output_path: None,
                        error: None,
                    },
                );
            }
        });

        match ytdlp::download(
            &ytdlp_bin,
            &ffmpeg_bin,
            &resolved_url,
            &download_dir,
            quality,
            progress_tx,
        )
        .await
        {
            Ok((output_path, cover_path)) => {
                let path_str = output_path.to_string_lossy().to_string();
                let cover_str = cover_path.as_ref().map(|p| p.to_string_lossy().to_string());
                let file_size = tokio::fs::metadata(&output_path)
                    .await
                    .map(|m| m.len())
                    .unwrap_or(0);

                let mut jobs = self.jobs.write().await;
                if let Some(job) = jobs.get_mut(job_id) {
                    job.status = DownloadStatus::Done;
                    job.progress = 1.0;
                    job.output_path = Some(path_str.clone());
                    job.cover_path = cover_str.clone();
                    self.emit_progress(app, job);

                    // Save to history.
                    let entry = HistoryEntry {
                        id: job.id.clone(),
                        title: job.title.clone(),
                        artist: job.artist.clone(),
                        album: job.album.clone(),
                        service: job.service,
                        quality: job.quality,
                        format: job
                            .format
                            .clone()
                            .unwrap_or_else(|| ytdlp::format_extension(quality).into()),
                        file_path: path_str.clone(),
                        file_size,
                        cover_path: cover_str,
                        source_url: url.clone(),
                        downloaded_at: chrono::Utc::now().to_rfc3339(),
                    };
                    if let Err(e) = Self::save_history_entry(&self.app_data, &entry).await {
                        tracing::warn!(%e, "Failed to save history entry");
                    }
                }
                tracing::info!(job_id, path = %path_str, "Download complete");
            }
            Err(e) => {
                self.fail_job(job_id, app, &e.to_string()).await;
            }
        }

        progress_forwarder.abort();
    }

    /// Mark a job as failed and emit the event.
    async fn fail_job(&self, job_id: &str, app: &tauri::AppHandle, error: &str) {
        let mut jobs = self.jobs.write().await;
        if let Some(job) = jobs.get_mut(job_id) {
            job.status = DownloadStatus::Failed;
            job.error = Some(error.to_string());
            self.emit_progress(app, job);
        }
        tracing::warn!(job_id, error, "Download failed");
    }

    fn emit_progress(&self, app: &tauri::AppHandle, job: &DownloadJob) {
        let _ = app.emit(
            "downloader:progress",
            ProgressEvent {
                job_id: job.id.clone(),
                status: job.status,
                progress: job.progress,
                output_path: job.output_path.clone(),
                error: job.error.clone(),
            },
        );
    }

    /// Get all jobs.
    pub async fn list_jobs(&self) -> Vec<DownloadJob> {
        self.jobs.read().await.values().cloned().collect()
    }

    /// Remove completed/failed jobs from the list.
    pub async fn clear_finished(&self) {
        let mut jobs = self.jobs.write().await;
        jobs.retain(|_, j| {
            j.status != DownloadStatus::Done && j.status != DownloadStatus::Failed
        });
    }

    /// Cancel a queued job. If already downloading, it stays running (cancellation
    /// of a child process is tricky and deferred to a future phase).
    pub async fn cancel_job(&self, job_id: &str) -> bool {
        let mut queue = self.queue.lock().await;
        if let Some(pos) = queue.iter().position(|id| id == job_id) {
            queue.remove(pos);
            let mut jobs = self.jobs.write().await;
            jobs.remove(job_id);
            return true;
        }
        false
    }

    /// Retry a failed job — clone its metadata, re-enqueue, and remove the old one.
    pub async fn retry_job(&self, job_id: &str) -> Option<String> {
        let old = {
            let jobs = self.jobs.read().await;
            jobs.get(job_id).cloned()
        };
        let old = old.filter(|j| j.status == DownloadStatus::Failed)?;
        self.jobs.write().await.remove(job_id);
        let result = SearchResult {
            id: old.id.clone(),
            title: old.title,
            artist: old.artist,
            album: old.album,
            duration_secs: None,
            thumbnail: old.thumbnail,
            url: old.url,
            service: old.service,
        };
        let new_id = self.enqueue(&result, old.quality).await;
        Some(new_id)
    }

    // ── History ──

    fn history_path(app_data: &Path) -> PathBuf {
        app_data.join("download_history.json")
    }

    async fn save_history_entry(app_data: &Path, entry: &HistoryEntry) -> Result<()> {
        let path = Self::history_path(app_data);
        let mut history = Self::load_history_inner(&path).await;
        history.insert(0, entry.clone());
        // Keep last 500 entries.
        history.truncate(500);
        let json = serde_json::to_string_pretty(&history)?;
        tokio::fs::write(&path, json).await?;
        Ok(())
    }

    async fn load_history_inner(path: &Path) -> Vec<HistoryEntry> {
        match tokio::fs::read_to_string(path).await {
            Ok(data) => serde_json::from_str(&data).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    pub async fn load_history(&self) -> Vec<HistoryEntry> {
        Self::load_history_inner(&Self::history_path(&self.app_data)).await
    }

    pub async fn clear_history(&self) -> Result<()> {
        let path = Self::history_path(&self.app_data);
        if path.exists() {
            tokio::fs::write(&path, "[]").await?;
        }
        Ok(())
    }

    pub async fn delete_history_entry(&self, entry_id: &str) -> Result<()> {
        let path = Self::history_path(&self.app_data);
        let mut history = Self::load_history_inner(&path).await;
        history.retain(|e| e.id != entry_id);
        let json = serde_json::to_string_pretty(&history)?;
        tokio::fs::write(&path, json).await?;
        Ok(())
    }

    // ── Storage Info ──

    pub async fn storage_info(&self) -> StorageInfo {
        let dir = self.download_dir.read().await.clone();
        let (total_files, total_size) = Self::dir_stats(&dir).await;
        StorageInfo {
            download_dir: dir.to_string_lossy().to_string(),
            total_files,
            total_size,
            total_size_human: Self::human_size(total_size),
        }
    }

    async fn dir_stats(dir: &Path) -> (u64, u64) {
        let mut files = 0u64;
        let mut size = 0u64;
        if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                if let Ok(meta) = entry.metadata().await {
                    if meta.is_file() {
                        files += 1;
                        size += meta.len();
                    }
                }
            }
        }
        (files, size)
    }

    fn human_size(bytes: u64) -> String {
        const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
        let mut size = bytes as f64;
        let mut unit = 0;
        while size >= 1024.0 && unit < UNITS.len() - 1 {
            size /= 1024.0;
            unit += 1;
        }
        format!("{:.1} {}", size, UNITS[unit])
    }
}

use std::path::Path;
