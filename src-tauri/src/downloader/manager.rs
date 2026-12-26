//! Download manager: queue, progress events, history and the download folder.

use crate::downloader::credentials::{self, StreamingCredentials};
use crate::downloader::types::*;
use crate::downloader::{deezer, flacora, lucida, qobuz, resolver, shared_creds, tidal, ytdlp};
use crate::downloader::ytdlp::Tools;
use anyhow::{Context, Result};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use tauri::Emitter;
use tokio::sync::{Mutex, RwLock};
use tokio_util::sync::CancellationToken;

/// Maximum concurrent downloads.
const MAX_CONCURRENT: usize = 3;

/// Central download manager shared via Tauri state.
pub struct DownloadManager {
    /// App data directory for the programs, history and unfinished downloads.
    app_data: PathBuf,
    /// Where finished files go.
    pub download_dir: RwLock<PathBuf>,
    jobs: RwLock<HashMap<String, DownloadJob>>,
    /// Stops the job with this id.
    stops: Mutex<HashMap<String, CancellationToken>>,
    queue: Mutex<VecDeque<String>>,
    active: AtomicUsize,
    order: AtomicU64,
    /// Set once the programs are known to be there.
    tools: Mutex<Option<Tools>>,
    /// One writer at a time, or entries would be lost.
    history_lock: Mutex<()>,
    /// Streaming service credentials.
    pub creds: RwLock<StreamingCredentials>,
    /// Cloudflare clearance cookie for Lucida.
    pub cf_clearance: RwLock<Option<String>>,
    /// User access token for authenticated API calls.
    pub access_token: RwLock<Option<String>>,
}

impl DownloadManager {
    /// `default_dir` is used until the user picks a folder.
    pub fn new(app_data: PathBuf, default_dir: PathBuf) -> Self {
        std::fs::remove_dir_all(app_data.join("download-work")).ok();
        let chosen = std::fs::read_to_string(app_data.join("download-folder.txt")).ok().map(PathBuf::from);
        let creds = credentials::load_credentials().unwrap_or_default();
        Self {
            download_dir: RwLock::new(chosen.filter(|d| d.is_dir()).unwrap_or(default_dir)),
            app_data,
            jobs: RwLock::default(),
            stops: Mutex::default(),
            queue: Mutex::default(),
            active: AtomicUsize::new(0),
            order: AtomicU64::new(0),
            tools: Mutex::default(),
            history_lock: Mutex::default(),
            creds: RwLock::new(creds),
            cf_clearance: RwLock::new(None),
            access_token: RwLock::new(None),
        }
    }

    pub fn app_data(&self) -> &Path {
        &self.app_data
    }

    pub async fn get_credentials(&self) -> StreamingCredentials {
        self.creds.read().await.clone()
    }

    /// Store the user's access token for authenticated server calls.
    pub async fn set_access_token(&self, token: Option<String>) {
        *self.access_token.write().await = token;
    }

    /// Fetch shared credentials from the R9-CLOUD server and merge with local.
    /// Requires a valid access token (user must be signed in).
    pub async fn init_shared_creds(&self) {
        let token = self.access_token.read().await.clone();
        let local = self.creds.read().await.clone();
        match shared_creds::fetch_and_merge(&local, token.as_deref()).await {
            Ok(merged) => {
                let changed = merged.has_deezer() != local.has_deezer()
                    || merged.has_tidal() != local.has_tidal()
                    || merged.has_qobuz() != local.has_qobuz();
                if changed {
                    tracing::info!("Loaded shared credentials from server");
                }
                *self.creds.write().await = merged;
            }
            Err(e) => {
                tracing::debug!(%e, "Could not fetch shared credentials (sign in required)");
            }
        }
    }

    pub async fn set_credentials(&self, creds: StreamingCredentials) -> Result<()> {
        credentials::save_credentials(&creds)?;
        *self.creds.write().await = creds;
        Ok(())
    }

    /// Changes the download folder and remembers it.
    pub async fn set_download_dir(&self, dir: PathBuf) -> Result<()> {
        tokio::fs::write(self.app_data.join("download-folder.txt"), dir.to_string_lossy().as_bytes()).await?;
        *self.download_dir.write().await = dir;
        Ok(())
    }

    pub async fn ready(&self) -> bool {
        self.tools.lock().await.is_some() || ytdlp::installed(&self.app_data).await
    }

    /// The programs downloads need, installed when missing.
    pub async fn tools(&self) -> Result<Tools> {
        let mut known = self.tools.lock().await;
        if let Some(tools) = known.as_ref() {
            return Ok(tools.clone());
        }
        let (ytdlp, ffmpeg, js_runtime) = tokio::join!(
            ytdlp::ensure_ytdlp(&self.app_data),
            ytdlp::ensure_ffmpeg(&self.app_data),
            ytdlp::ensure_js_runtime(&self.app_data),
        );
        let js_runtime = js_runtime.inspect_err(|e| tracing::warn!(%e, "No JavaScript runtime")).ok();
        let tools = Tools { ytdlp: ytdlp?, ffmpeg: ffmpeg?, js_runtime };
        if tools.js_runtime.is_some() {
            *known = Some(tools.clone());
        }
        let app_data = self.app_data.clone();
        tokio::spawn(async move {
            if let Err(e) = ytdlp::refresh_ytdlp(&app_data, false).await {
                tracing::warn!(%e, "yt-dlp was not updated");
            }
        });
        Ok(tools)
    }

    pub async fn search(&self, query: &str, service: Service, max_results: usize) -> Result<Vec<SearchResult>> {
        ytdlp::search(&self.tools().await?, query, service, max_results).await
    }

    pub async fn open_link(&self, link: &str) -> Result<Vec<SearchResult>> {
        use crate::downloader::links;
        let service = links::detect_service(link);

        // Streaming services: return metadata directly, download via Lucida/Deezer.
        // Do NOT send these through yt-dlp (which would match a YouTube video).
        if links::needs_match(service) {
            let track = links::track(link, service).await?;
            return Ok(vec![SearchResult {
                id: link.to_string(),
                title: track.title,
                artist: track.artist,
                album: None,
                duration_secs: track.duration_secs,
                thumbnail: track.thumbnail,
                url: link.to_string(),
                service,
                live: false,
                matched_from: None,
            }]);
        }

        ytdlp::open_link(&self.tools().await?, link).await
    }

    /// Enqueue a new download job. Returns the job ID.
    pub async fn enqueue(&self, result: &SearchResult, quality: Quality) -> String {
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
            speed: None,
            eta_secs: None,
            order: self.order.fetch_add(1, Ordering::Relaxed),
            output_path: None,
            error: None,
            format: Some(ytdlp::format_extension(quality).into()),
        };
        self.jobs.write().await.insert(id.clone(), job);
        self.stops.lock().await.insert(id.clone(), CancellationToken::new());
        self.queue.lock().await.push_back(id.clone());
        id
    }

    /// The next job, when there is one and a place is free.
    async fn try_dequeue(&self) -> Option<String> {
        let mut queue = self.queue.lock().await;
        if self.active.load(Ordering::SeqCst) >= MAX_CONCURRENT {
            return None;
        }
        let id = queue.pop_front()?;
        self.active.fetch_add(1, Ordering::SeqCst);
        Some(id)
    }

    /// Starts waiting downloads up to the limit. Each finished one calls it again.
    pub fn pump(self: &Arc<Self>, app: tauri::AppHandle) {
        let manager = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(id) = manager.try_dequeue().await {
                let (manager, app) = (Arc::clone(&manager), app.clone());
                tokio::spawn(async move {
                    manager.run_download(&id, &app).await;
                    manager.active.fetch_sub(1, Ordering::SeqCst);
                    manager.pump(app);
                });
            }
        });
    }

    async fn run_download(&self, id: &str, app: &tauri::AppHandle) {
        let Some(stop) = self.stops.lock().await.get(id).cloned() else { return };
        let Some(job) = self.update(id, app, |j| j.status = DownloadStatus::Downloading).await else { return };

        let download_dir = self.download_dir.read().await.clone();
        tokio::fs::create_dir_all(&download_dir).await.ok();

        // Log download start to server (fire-and-forget).
        let log_id = if let Some(token) = self.access_token.read().await.clone() {
            let quality_str = format!("{:?}", job.quality);
            let service_str = format!("{}", job.service);
            shared_creds::log_download_start(
                &token, &job.title, &job.artist, &service_str, &quality_str, &job.url,
            )
            .await
            .unwrap_or(0)
        } else {
            0
        };

        // Try Flacora extensions first (direct streaming download).
        if let Some(file) = self.try_flacora(id, app, &job, &download_dir, &stop).await {
            self.stops.lock().await.remove(id);
            match file {
                Ok(path) => {
                    self.finish_success(id, app, &job, &path, log_id).await;
                    return;
                }
                Err(e) if e.to_string() == "cancelled" => {
                    self.jobs.write().await.remove(id);
                    let _ = app.emit("downloader:removed", id);
                    return;
                }
                Err(e) => {
                    tracing::warn!(service = %job.service, %e, "Flacora extension failed, trying native/yt-dlp");
                }
            }
        }

        // Try Lucida for streaming service links (only if cf_clearance was set manually).
        if lucida::lucida_supports(&job.url) && self.cf_clearance.read().await.is_some() {
            if let Some(result) = self.try_lucida(id, app, &job, &download_dir).await {
                self.stops.lock().await.remove(id);
                match result {
                    Ok((file, _cover)) => {
                        self.finish_success(id, app, &job, &file, log_id).await;
                        return;
                    }
                    Err(e) => {
                        tracing::warn!(service = %job.service, %e, "Lucida failed, trying Deezer/native/yt-dlp");
                    }
                }
            }
        }

        // Try native downloader for services with credentials (before anonymous).
        let creds = self.creds.read().await.clone();

        let native_first = match job.service {
            Service::Deezer if creds.has_deezer() => {
                self.run_native_deezer(id, app, &job.url, job.quality, &download_dir, &creds).await
            }
            Service::Qobuz if creds.has_qobuz() => {
                self.run_native_qobuz(id, app, &job.url, job.quality, &download_dir, &creds).await
            }
            Service::Tidal if creds.has_tidal() => {
                self.run_native_tidal(id, app, &job.url, job.quality, &download_dir, &creds).await
            }
            _ => None,
        };

        if let Some(native) = native_first {
            self.stops.lock().await.remove(id);
            match native {
                Ok((file, _cover)) => {
                    self.finish_success(id, app, &job, &file, log_id).await;
                    return;
                }
                Err(e) => {
                    tracing::warn!(service = %job.service, %e, "Native download failed, trying anonymous/yt-dlp");
                }
            }
        }

        // Try anonymous Deezer download (no credentials needed).
        // If the URL is Spotify/Apple/Tidal, resolve to Deezer first via metadata search.
        if let Some(result) = self.try_anonymous_deezer(id, app, &job, &download_dir).await {
            self.stops.lock().await.remove(id);
            match result {
                Ok((file, _cover)) => {
                    self.finish_success(id, app, &job, &file, log_id).await;
                    return;
                }
                Err(e) => {
                    tracing::warn!(service = %job.service, %e, "Anonymous Deezer failed, trying yt-dlp");
                }
            }
        }

        // For streaming services (Spotify/Apple/Tidal/Qobuz/Deezer): do NOT
        // fall back to yt-dlp. These must be downloaded from their native source.
        if lucida::lucida_supports(&job.url) || resolver::needs_resolution(&job.url) || job.service == Service::Deezer {
            self.stops.lock().await.remove(id);
            let msg = "โหลดไม่สำเร็จ — เพลงนี้อาจจำกัดภูมิภาค ลองเพลงอื่นหรือตั้งค่า credentials ในหน้าตั้งค่า";
            tracing::warn!(id, url = %job.url, msg);
            self.log_failure(log_id, msg).await;
            self.update(id, app, |j| {
                j.status = DownloadStatus::Failed;
                (j.speed, j.eta_secs) = (None, None);
                j.error = Some(msg.to_string());
            })
            .await;
            return;
        }

        // yt-dlp fallback — only for YouTube, SoundCloud, Bandcamp, etc.
        let work = self.app_data.join("download-work").join(id);
        let result = match self.attempt(&job, &work, &stop, app).await {
            Err(e) if may_pass(&e.to_string()) && !stop.is_cancelled() => {
                tracing::warn!(%e, "Download failed, trying once more");
                if let Err(e) = ytdlp::refresh_ytdlp(&self.app_data, true).await {
                    tracing::warn!(%e, "yt-dlp was not updated");
                }
                self.attempt(&job, &work, &stop, app).await
            }
            other => other,
        };
        tokio::fs::remove_dir_all(&work).await.ok();
        self.stops.lock().await.remove(id);

        match result {
            Ok(file) => {
                self.finish_success(id, app, &job, &file, log_id).await;
            }
            Err(e) if e.to_string() == ytdlp::CANCELLED => {
                self.jobs.write().await.remove(id);
                let _ = app.emit("downloader:removed", id);
            }
            Err(e) => {
                tracing::warn!(id, error = %e, "Download failed");
                self.log_failure(log_id, &e.to_string()).await;
                self.update(id, app, |j| {
                    j.status = DownloadStatus::Failed;
                    (j.speed, j.eta_secs) = (None, None);
                    j.error = Some(e.to_string());
                })
                .await;
            }
        }
    }

    async fn attempt(&self, job: &DownloadJob, work: &Path, stop: &CancellationToken, app: &tauri::AppHandle) -> Result<PathBuf> {
        let tools = tokio::select! {
            tools = self.tools() => tools.context("Failed to set up the downloader")?,
            _ = stop.cancelled() => anyhow::bail!(ytdlp::CANCELLED),
        };
        let folder = self.download_dir.read().await.clone();
        let mut seen = job.clone();
        ytdlp::download(&tools, &job.url, &folder, work, job.quality, stop, |p| {
            seen.status = if p.converting { DownloadStatus::Converting } else { DownloadStatus::Downloading };
            (seen.progress, seen.speed, seen.eta_secs) = (p.fraction, p.speed, p.eta_secs);
            if let Ok(mut jobs) = self.jobs.try_write() {
                jobs.insert(seen.id.clone(), seen.clone());
            }
            let _ = app.emit("downloader:job", &seen);
        })
        .await
    }

    // ── Flacora extension runner ──

    async fn try_flacora(
        &self,
        job_id: &str,
        app: &tauri::AppHandle,
        job: &DownloadJob,
        out_dir: &Path,
        stop: &CancellationToken,
    ) -> Option<Result<PathBuf>> {
        let extensions = flacora::discover_extensions(&self.app_data);
        let ext = flacora::find_downloader(&extensions, &job.url)?;
        tracing::info!(
            extension = %ext.manifest.name,
            url = %job.url,
            "Using Flacora extension"
        );

        let jid = job_id.to_string();
        let app2 = app.clone();
        Some(
            flacora::run_extension(ext, &job.url, out_dir, stop, move |p| {
                let progress = p.progress;
                let status = if progress >= 1.0 { "done" } else { "downloading" };
                let _ = app2.emit(
                    "downloader:job",
                    serde_json::json!({
                        "id": jid,
                        "progress": progress,
                        "status": status,
                        "stage": p.stage,
                    }),
                );
            })
            .await,
        )
    }

    // ── Lucida (FLAC lossless from streaming services) ──

    async fn try_lucida(
        &self,
        job_id: &str,
        app: &tauri::AppHandle,
        job: &DownloadJob,
        out_dir: &Path,
    ) -> Option<Result<(PathBuf, Option<PathBuf>)>> {
        let cf = self.cf_clearance.read().await.clone();
        let jid = job_id.to_string();
        let app2 = app.clone();
        Some(
            lucida::download_via_lucida(
                &job.url,
                job.quality,
                out_dir,
                cf.as_deref(),
                move |pct| {
                    let _ = app2.emit("downloader:job", serde_json::json!({
                        "id": jid, "progress": pct, "status": "downloading",
                    }));
                },
            )
            .await,
        )
    }

    // ── Anonymous Deezer (no credentials) ──

    async fn try_anonymous_deezer(
        &self,
        job_id: &str,
        app: &tauri::AppHandle,
        job: &DownloadJob,
        out_dir: &Path,
    ) -> Option<Result<(PathBuf, Option<PathBuf>)>> {
        // Direct Deezer URL — extract track ID.
        let track_id = if job.service == Service::Deezer {
            deezer::extract_track_id(&job.url)?
        } else if resolver::needs_resolution(&job.url) {
            // Resolve Spotify/Apple/Tidal → Deezer track ID via metadata + Deezer search.
            match resolver::resolve_to_deezer(&job.url).await {
                Ok(Some(id)) => {
                    tracing::info!(source = %job.url, deezer_id = %id, "Resolved to Deezer via metadata search");
                    id
                }
                Ok(None) => return None,
                Err(e) => {
                    tracing::warn!(%e, "Cross-platform resolution failed");
                    return None;
                }
            }
        } else {
            return None;
        };

        let jid = job_id.to_string();
        let app2 = app.clone();
        Some(
            deezer::download_anonymous(&track_id, job.quality, out_dir, |pct| {
                let _ = app2.emit("downloader:job", serde_json::json!({
                    "id": jid, "progress": pct, "status": "downloading",
                }));
            })
            .await,
        )
    }

    async fn finish_success(&self, id: &str, app: &tauri::AppHandle, job: &DownloadJob, file: &Path, log_id: i64) {
        let file_size = tokio::fs::metadata(file).await.map_or(0, |m| m.len());
        let format = file
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_else(|| ytdlp::format_extension(job.quality).into());
        let entry = HistoryEntry {
            id: job.id.clone(),
            title: job.title.clone(),
            artist: job.artist.clone(),
            album: job.album.clone(),
            service: job.service,
            quality: job.quality,
            format: format.clone(),
            file_path: file.to_string_lossy().into_owned(),
            file_size,
            thumbnail: job.thumbnail.clone(),
            source_url: job.url.clone(),
            downloaded_at: chrono::Utc::now().to_rfc3339(),
        };
        {
            let _one = self.history_lock.lock().await;
            if let Err(e) = Self::save_history_entry(&self.app_data, &entry).await {
                tracing::warn!(%e, "Failed to save history entry");
            }
        }
        if log_id > 0 {
            if let Some(token) = self.access_token.read().await.clone() {
                let _ = shared_creds::log_download_update(
                    &token, log_id, "completed", "", &format, file_size as i64, 0,
                ).await;
            }
        }
        self.update(id, app, |j| {
            j.status = DownloadStatus::Done;
            j.progress = 1.0;
            (j.speed, j.eta_secs) = (None, None);
            j.output_path = Some(entry.file_path.clone());
        })
        .await;
    }

    async fn log_failure(&self, log_id: i64, error: &str) {
        if log_id > 0 {
            if let Some(token) = self.access_token.read().await.clone() {
                let _ = shared_creds::log_download_update(
                    &token, log_id, "failed", error, "", 0, 0,
                ).await;
            }
        }
    }

    // ── Native downloaders ──

    /// Native Deezer download (Blowfish CBC decryption).
    async fn run_native_deezer(
        &self,
        job_id: &str,
        app: &tauri::AppHandle,
        url: &str,
        quality: Quality,
        out_dir: &Path,
        creds: &StreamingCredentials,
    ) -> Option<Result<(PathBuf, Option<PathBuf>)>> {
        let track_id = deezer::extract_track_id(url)?;
        let client = match deezer::build_client(&creds.deezer_arl) {
            Ok(c) => c,
            Err(e) => return Some(Err(e)),
        };
        let jid = job_id.to_string();
        let app2 = app.clone();
        Some(
            deezer::download(&client, &track_id, quality, out_dir, |pct| {
                let _ = app2.emit("downloader:job", serde_json::json!({
                    "id": jid, "progress": pct, "status": "downloading",
                }));
            })
            .await,
        )
    }

    /// Native Qobuz download (signed URL, no DRM).
    async fn run_native_qobuz(
        &self,
        job_id: &str,
        app: &tauri::AppHandle,
        url: &str,
        quality: Quality,
        out_dir: &Path,
        creds: &StreamingCredentials,
    ) -> Option<Result<(PathBuf, Option<PathBuf>)>> {
        let track_id = qobuz::extract_track_id(url)?;
        let client = match qobuz::build_client(&creds.qobuz_token, &creds.qobuz_app_id) {
            Ok(c) => c,
            Err(e) => return Some(Err(e)),
        };
        let jid = job_id.to_string();
        let app2 = app.clone();
        Some(
            qobuz::download(&client, &creds.qobuz_app_id, &creds.qobuz_app_secret, &track_id, quality, out_dir, |pct| {
                let _ = app2.emit("downloader:job", serde_json::json!({
                    "id": jid, "progress": pct, "status": "downloading",
                }));
            })
            .await,
        )
    }

    /// Native Tidal download (OAuth2, DASH manifest).
    async fn run_native_tidal(
        &self,
        job_id: &str,
        app: &tauri::AppHandle,
        url: &str,
        quality: Quality,
        out_dir: &Path,
        creds: &StreamingCredentials,
    ) -> Option<Result<(PathBuf, Option<PathBuf>)>> {
        let track_id = tidal::extract_track_id(url)?;
        let client = match tidal::build_client(&creds.tidal_access_token) {
            Ok(c) => c,
            Err(e) => return Some(Err(e)),
        };
        let jid = job_id.to_string();
        let app2 = app.clone();
        Some(
            tidal::download(&client, &creds.tidal_country_code, &track_id, quality, out_dir, |pct| {
                let _ = app2.emit("downloader:job", serde_json::json!({
                    "id": jid, "progress": pct, "status": "downloading",
                }));
            })
            .await,
        )
    }

    /// Changes a job and tells the window.
    async fn update(&self, id: &str, app: &tauri::AppHandle, change: impl FnOnce(&mut DownloadJob)) -> Option<DownloadJob> {
        let mut jobs = self.jobs.write().await;
        let job = jobs.get_mut(id)?;
        change(job);
        let _ = app.emit("downloader:job", &*job);
        Some(job.clone())
    }

    /// All jobs, newest first.
    pub async fn list_jobs(&self) -> Vec<DownloadJob> {
        let mut jobs: Vec<_> = self.jobs.read().await.values().cloned().collect();
        jobs.sort_by_key(|j| std::cmp::Reverse(j.order));
        jobs
    }

    /// Remove completed/failed jobs from the list.
    pub async fn clear_finished(&self) {
        self.jobs.write().await.retain(|_, j| !matches!(j.status, DownloadStatus::Done | DownloadStatus::Failed));
    }

    /// Stops a job, waiting or running, or takes a finished one off the list.
    pub async fn cancel_job(&self, id: &str) {
        let waiting = {
            let mut queue = self.queue.lock().await;
            let before = queue.len();
            queue.retain(|q| q != id);
            queue.len() < before
        };
        let stop = self.stops.lock().await.get(id).cloned();
        match stop {
            Some(stop) if !waiting => stop.cancel(),
            _ => {
                self.stops.lock().await.remove(id);
                self.jobs.write().await.remove(id);
            }
        }
    }

    /// Queues a failed job again in place of the old one.
    pub async fn retry_job(&self, id: &str) -> Option<String> {
        let old = {
            let mut jobs = self.jobs.write().await;
            if jobs.get(id)?.status != DownloadStatus::Failed {
                return None;
            }
            jobs.remove(id)?
        };
        let result = SearchResult {
            id: old.id,
            title: old.title,
            artist: old.artist,
            album: old.album,
            duration_secs: None,
            thumbnail: old.thumbnail,
            url: old.url,
            service: old.service,
            live: false,
            matched_from: None,
        };
        Some(self.enqueue(&result, old.quality).await)
    }

    // ── History ──

    fn history_path(app_data: &Path) -> PathBuf {
        app_data.join("download_history.json")
    }

    async fn save_history_entry(app_data: &Path, entry: &HistoryEntry) -> Result<()> {
        let path = Self::history_path(app_data);
        let mut history = Self::load_history_inner(&path).await;
        history.insert(0, entry.clone());
        history.truncate(500);
        let json = serde_json::to_string_pretty(&history)?;
        let new = path.with_extension("json.new");
        tokio::fs::write(&new, json).await?;
        tokio::fs::rename(&new, &path).await?;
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
        let _one = self.history_lock.lock().await;
        let path = Self::history_path(&self.app_data);
        if path.exists() {
            tokio::fs::write(&path, "[]").await?;
        }
        Ok(())
    }

    pub async fn delete_history_entry(&self, entry_id: &str) -> Result<()> {
        let _one = self.history_lock.lock().await;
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

/// Whether trying again can help: refused or dropped connections, not a video
/// that is private or gone.
fn may_pass(error: &str) -> bool {
    let error = error.to_lowercase();
    ["403", "429", "timed out", "stopped answering", "connection", "reset", "unable to download"].iter().any(|s| error.contains(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_passing_troubles_are_tried_again() {
        assert!(may_pass("unable to download video data: HTTP Error 403: Forbidden"));
        assert!(!may_pass("[youtube] abc: Private video. Sign in"));
        assert!(!may_pass(ytdlp::CANCELLED));
    }

    #[tokio::test]
    async fn the_folder_is_remembered_and_jobs_keep_their_order() {
        let t = tempfile::tempdir().unwrap();
        let (data, music) = (t.path().join("data"), t.path().join("music"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&music).unwrap();
        let m = DownloadManager::new(data.clone(), t.path().into());
        m.set_download_dir(music.clone()).await.unwrap();
        let m = DownloadManager::new(data, t.path().into());
        assert_eq!(*m.download_dir.read().await, music);

        let song = |title: &str| SearchResult {
            id: "x".into(), title: title.into(), artist: "a".into(), album: None, duration_secs: None,
            thumbnail: None, url: "https://x".into(), service: Service::Youtube, live: false, matched_from: None,
        };
        for title in ["1", "2", "3", "4"] {
            m.enqueue(&song(title), Quality::High).await;
        }
        let titles = |jobs: Vec<DownloadJob>| jobs.into_iter().map(|j| j.title).collect::<Vec<_>>();
        assert_eq!(titles(m.list_jobs().await), ["4", "3", "2", "1"]);
        let first = m.list_jobs().await.pop().unwrap().id;
        m.cancel_job(&first).await;
        assert_eq!(titles(m.list_jobs().await), ["4", "3", "2"]);
        for _ in 0..3 {
            assert!(m.try_dequeue().await.is_some());
        }
        m.enqueue(&song("5"), Quality::High).await;
        assert!(m.try_dequeue().await.is_none(), "three at a time");
    }
}
