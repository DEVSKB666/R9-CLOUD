//! Download manager — queue, concurrency, progress events.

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
            status: DownloadStatus::Queued,
            progress: 0.0,
            output_path: None,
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
        let (url, quality) = {
            let mut jobs = self.jobs.write().await;
            let Some(job) = jobs.get_mut(job_id) else {
                return;
            };
            job.status = DownloadStatus::Downloading;
            self.emit_progress(app, job);
            (job.url.clone(), job.quality)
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

        // Spawn progress forwarder — streams yt-dlp percentage to the frontend.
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

        // Run the download.
        match ytdlp::download(&ytdlp_bin, &ffmpeg_bin, &url, &download_dir, quality, progress_tx)
            .await
        {
            Ok(output_path) => {
                let path_str = output_path.to_string_lossy().to_string();
                let mut jobs = self.jobs.write().await;
                if let Some(job) = jobs.get_mut(job_id) {
                    job.status = DownloadStatus::Done;
                    job.progress = 1.0;
                    job.output_path = Some(path_str.clone());
                    self.emit_progress(app, job);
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
    /// Returns the new job ID, or `None` if the original was not found/not failed.
    pub async fn retry_job(&self, job_id: &str) -> Option<String> {
        let old = {
            let jobs = self.jobs.read().await;
            jobs.get(job_id).cloned()
        };
        let old = old.filter(|j| j.status == DownloadStatus::Failed)?;
        // Remove the failed job.
        self.jobs.write().await.remove(job_id);
        // Re-enqueue with the same parameters.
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
}

// Needs Clone for the jobs RwLock sharing — wrap in Arc at the state level.
// The DownloadManager itself is stored as Arc<DownloadManager> in Tauri state.
