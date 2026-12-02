//! Instant previews: lossless preview files from the CDN, cached on disk and played
//! from memory (instant seek and scrub). Content-addressed by the server, so an
//! object never changes and is downloaded at most once.
use crate::State;
use anyhow::{ensure, Context, Result};
use samplevault_library::audio::{self, Audio};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{Duration, SystemTime},
};

const INDEX_PREFIX: &str = "preview-cache:";
const ORIGIN_KEY: &str = "preview-cdn-origin";
/// Preview descriptors looked up ahead of a click (see [`lookup`]).
const META_PREFIX: &str = "preview-meta:";
const META_TTL_SECS: i64 = 24 * 3600;

fn unix_now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn known_meta(state: &State, id: &str) -> Option<serde_json::Value> {
    let raw = state.library.get_value(&format!("{META_PREFIX}{id}")).ok()??;
    let stored: serde_json::Value = serde_json::from_str(&raw).ok()?;
    (unix_now() - stored["at"].as_i64()? < META_TTL_SECS).then(|| stored["preview"].clone()).filter(|p| p.is_object())
}

/// Whether a lossless preview is on disk or already looked up for this sound.
pub fn has_preview(state: &State, id: &str) -> bool {
    cached(state, id).is_some() || known_meta(state, id).is_some()
}

/// One sound's preview descriptor from the lookup endpoint, remembered like
/// [`lookup`] does. None when it has no preview or the request fails.
async fn lookup_one(state: &State, id: &str) -> Option<serde_json::Value> {
    let response = crate::remote::request(state, "POST", "/v1/previews/lookup", Some(serde_json::json!({"ids": [id]})))
        .await
        .ok()?;
    let preview = response["previews"].get(id).filter(|p| p.is_object())?.clone();
    let url = url::Url::parse(preview["url"].as_str()?).ok()?;
    if !valid_url(&url) {
        return None;
    }
    let stored = serde_json::json!({"at": unix_now(), "preview": preview}).to_string();
    let _ = state.library.set_value(&format!("{META_PREFIX}{id}"), &stored);
    Some(preview)
}

fn forget_meta(state: &State, id: &str) {
    let _ = state.library.delete_value(&format!("{META_PREFIX}{id}"));
}

/// Fetch preview descriptors for sounds about to be shown (one API round trip for
/// the whole page), so clicking any of them goes straight to the CDN.
pub async fn lookup(state: &State, ids: Vec<String>) -> Result<usize> {
    // Searches run on every keystroke: skip ids handled recently without touching disk.
    static RECENT: OnceLock<Mutex<std::collections::HashMap<String, i64>>> = OnceLock::new();
    let now = unix_now();
    let fresh: Vec<String> = {
        let mut recent = RECENT.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        if recent.len() > 50_000 {
            recent.clear();
        }
        let mut fresh = Vec::new();
        for id in ids {
            if fresh.len() >= 200 {
                break;
            }
            if recent.get(&id).is_none_or(|at| now - at > META_TTL_SECS / 2) {
                recent.insert(id.clone(), now);
                fresh.push(id);
            }
        }
        fresh
    };
    if fresh.is_empty() {
        return Ok(0);
    }
    // One query for what is already on disk or already looked up.
    let keys: Vec<String> = fresh.iter().flat_map(|id| [format!("{INDEX_PREFIX}{id}"), format!("{META_PREFIX}{id}")]).collect();
    let library = state.library.clone();
    let known = tauri::async_runtime::spawn_blocking(move || library.get_values(&keys)).await??;
    let wanted: Vec<String> = fresh
        .into_iter()
        .filter(|id| {
            !known.contains_key(&format!("{INDEX_PREFIX}{id}"))
                && known
                    .get(&format!("{META_PREFIX}{id}"))
                    .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
                    .and_then(|v| v["at"].as_i64())
                    .is_none_or(|at| now - at >= META_TTL_SECS)
        })
        .collect();
    if wanted.is_empty() {
        return Ok(0);
    }
    let response = crate::remote::request(state, "POST", "/v1/previews/lookup", Some(serde_json::json!({"ids": wanted}))).await?;
    let pairs: Vec<(String, String)> = response["previews"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, p)| p["url"].as_str().and_then(|u| url::Url::parse(u).ok()).is_some_and(|u| valid_url(&u)))
        .map(|(id, p)| (format!("{META_PREFIX}{id}"), serde_json::json!({"at": now, "preview": p}).to_string()))
        .collect();
    let library = state.library.clone();
    let stored = pairs.len();
    tauri::async_runtime::spawn_blocking(move || library.set_values(&pairs)).await??;
    Ok(stored)
}
const DEFAULT_LIMIT: u64 = 8 * 1024 * 1024 * 1024;
const MAX_PREVIEW_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub file: String,
    pub bytes: u64,
    pub lufs: Option<f64>,
    pub peak: Option<f64>,
}

fn dir(state: &State) -> PathBuf {
    state.library.cache_dir().join("previews")
}

/// Previews already on disk for this sample.
pub fn cached(state: &State, id: &str) -> Option<(PathBuf, Entry)> {
    let raw = state.library.get_value(&format!("{INDEX_PREFIX}{id}")).ok()??;
    let entry: Entry = serde_json::from_str(&raw).ok()?;
    let path = dir(state).join(&entry.file);
    let size = std::fs::metadata(&path).ok()?.len();
    (size == entry.bytes).then_some((path, entry))
}

fn valid_url(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|h| h.ends_with(".r9clubradio.com") || h.ends_with(".r2.dev"))
        && url.username().is_empty()
        && url.password().is_none()
}

fn file_name(url: &url::Url) -> Result<String> {
    let name = url.path_segments().and_then(|mut s| s.next_back()).unwrap_or_default();
    ensure!(
        !name.is_empty() && name.len() <= 100 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'),
        "Unexpected preview object name"
    );
    Ok(name.to_owned())
}

/// Single-flight per sample so hover-prefetch and play never download twice.
fn inflight() -> &'static Mutex<std::collections::HashSet<String>> {
    static SET: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    SET.get_or_init(Default::default)
}

/// Fetch the preview for `id` into the disk cache. `Ok(None)` when the server has
/// not derived one yet (the caller falls back to streaming the original).
pub async fn fetch(state: &State, id: &str) -> Result<Option<(PathBuf, Entry)>> {
    if let Some(hit) = cached(state, id) {
        return Ok(Some(hit));
    }
    if !inflight().lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_owned()) {
        // Another task is downloading it; wait briefly for it to land.
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if let Some(hit) = cached(state, id) {
                return Ok(Some(hit));
            }
        }
        return Ok(None);
    }
    let result = download(state, id).await;
    inflight().lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    result
}

async fn download(state: &State, id: &str) -> Result<Option<(PathBuf, Entry)>> {
    // Hover prefetch: use the descriptor already looked up for the rows on screen;
    // a playback grant per hover counted against the server's per-user limit
    // (60/min) and fast scrolling made real plays fail with 429.
    let known = match known_meta(state, id) {
        Some(preview) => Some(preview),
        None => lookup_one(state, id).await,
    };
    let preview = match known {
        Some(preview) => preview,
        None => {
            let grant = crate::listen_source::playback_grant(state, id).await?;
            match grant.get("preview").filter(|p| p.is_object()) {
                Some(preview) => preview.clone(),
                None => return Ok(None),
            }
        }
    };
    let url = url::Url::parse(preview["url"].as_str().context("Preview URL missing")?)?;
    ensure!(valid_url(&url), "Untrusted preview host");
    remember_origin(state, &url);
    let expected = preview["bytes"].as_u64().context("Preview size missing")?;
    ensure!(expected > 0 && expected <= MAX_PREVIEW_BYTES, "Preview size out of range");
    let name = file_name(&url)?;
    let directory = dir(state);
    tokio::fs::create_dir_all(&directory).await?;
    let path = directory.join(&name);
    if tokio::fs::metadata(&path).await.map(|m| m.len()) .ok() != Some(expected) {
        let response = state
            .http
            .get(url)
            .timeout(Duration::from_secs(120))
            .send()
            .await?
            .error_for_status()?;
        let bytes = response.bytes().await?;
        ensure!(bytes.len() as u64 == expected, "Preview download was incomplete");
        write_atomic(&directory, &name, &bytes).await?;
    }
    let entry = Entry { file: name, bytes: expected, lufs: preview["lufs"].as_f64(), peak: preview["peak"].as_f64() };
    remember(state, id, &entry)?;
    Ok(Some((path, entry)))
}

async fn write_atomic(directory: &std::path::Path, name: &str, bytes: &[u8]) -> Result<()> {
    let partial = directory.join(format!("{name}.{}.part", std::process::id()));
    tokio::fs::write(&partial, bytes).await?;
    tokio::fs::rename(&partial, directory.join(name)).await?;
    Ok(())
}

/// Index a cached preview and keep the cache under the size limit.
fn remember(state: &State, id: &str, entry: &Entry) -> Result<()> {
    state.library.set_value(&format!("{INDEX_PREFIX}{id}"), &serde_json::to_string(entry)?)?;
    let library = state.library.clone();
    // Settings → Storage "cache size" (also chosen in first-run setup) bounds the cache.
    let limit = library
        .settings()
        .map(|s| u64::from(s.cache_limit_gb.max(1)) * 1024 * 1024 * 1024)
        .unwrap_or(DEFAULT_LIMIT);
    tauri::async_runtime::spawn_blocking(move || evict(&library.cache_dir().join("previews"), limit));
    Ok(())
}

/// How a progressive preview hands audio to the player.
pub trait Sink: Send + Sync + 'static {
    /// First playable part; returns the player generation, or `None` if this
    /// request was superseded (another sound selected) and playback must not start.
    fn start(&self, audio: Audio, total_seconds: f64) -> Option<u64>;
    /// A longer buffer (or the complete one).
    fn extend(&self, generation: u64, audio: Audio, complete: bool);
    /// False once the user moved on: the download is cancelled.
    fn wanted(&self) -> bool;
}

/// Outcome of [`stream_and_play`].
pub enum Streamed {
    /// Audio is playing; the rest downloads in the background into the disk cache.
    Playing,
    /// The server has no preview for this sound yet.
    NoPreview,
    /// The request was superseded before audio started.
    Superseded,
}

/// Play a preview while it downloads: stream it from the CDN (one warm HTTP/2
/// connection), decode progressively, start the player as soon as the first quarter
/// second is ready, then grow the buffer. The finished file lands in the disk cache.
pub async fn stream_and_play(state: &State, id: &str, sink: std::sync::Arc<dyn Sink>) -> Result<Streamed> {
    stream_preview(state, id, sink, true).await
}

/// `use_lookup: false` after a stale descriptor: go straight to a fresh grant.
async fn stream_preview(state: &State, id: &str, sink: std::sync::Arc<dyn Sink>, use_lookup: bool) -> Result<Streamed> {
    use samplevault_library::progressive::{decode_progressive, Growing, Progress};
    let started = std::time::Instant::now();
    // Looked up ahead of time → no API round trip on the click.
    // Not looked up yet (clicked before the page's lookup finished, or played from a
    // list that never ran one): the lookup endpoint is a database read, a grant also
    // verifies the original source and can take seconds.
    let known = match known_meta(state, id) {
        Some(preview) => Some(preview),
        None if use_lookup => lookup_one(state, id).await,
        None => None,
    };
    let from_lookup = known.is_some();
    let preview = match known {
        Some(preview) => preview,
        None => {
            let grant = crate::listen_source::playback_grant(state, id).await?;
            match grant.get("preview").filter(|p| p.is_object()) {
                Some(preview) => preview.clone(),
                None => return Ok(Streamed::NoPreview),
            }
        }
    };
    let grant_ms = started.elapsed().as_millis();
    let url = url::Url::parse(preview["url"].as_str().context("Preview URL missing")?)?;
    ensure!(valid_url(&url), "Untrusted preview host");
    remember_origin(state, &url);
    let expected = preview["bytes"].as_u64().context("Preview size missing")?;
    ensure!(expected > 0 && expected <= MAX_PREVIEW_BYTES, "Preview size out of range");
    let name = file_name(&url)?;
    let extension = name.rsplit_once('.').map(|(_, e)| e.to_owned()).unwrap_or_default();
    let total = match (preview["frames"].as_f64(), preview["rate"].as_f64()) {
        (Some(frames), Some(rate)) if rate > 0. => frames / rate,
        _ => f64::NAN,
    };
    let entry = Entry { file: name.clone(), bytes: expected, lufs: preview["lufs"].as_f64(), peak: preview["peak"].as_f64() };
    let response = state.http.get(url).timeout(Duration::from_secs(120)).send().await?;
    if from_lookup && response.status().is_client_error() {
        // Stale descriptor (sound re-derived): forget it and use a fresh grant.
        forget_meta(state, id);
        return Box::pin(stream_preview(state, id, sink, false)).await;
    }
    let mut response = response.error_for_status()?;
    let ttfb_ms = started.elapsed().as_millis();
    if !sink.wanted() {
        return Ok(Streamed::Superseded);
    }

    let growing = Growing::new();
    let reader = growing.reader(Duration::from_secs(20));
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<bool>();
    let decoder_sink = sink.clone();
    let decoder = tauri::async_runtime::spawn_blocking(move || {
        let mut ready_tx = Some(ready_tx);
        let mut generation = None;
        decode_progressive(reader, &extension, 0.25, 1.0, |progress| match progress {
            Progress::Ready(audio) => {
                generation = decoder_sink.start(audio, total);
                if let Some(tx) = ready_tx.take() {
                    let _ = tx.send(generation.is_some());
                }
            }
            Progress::More(audio) => {
                if let Some(g) = generation {
                    decoder_sink.extend(g, audio, false);
                }
            }
            Progress::Complete(audio) => {
                if let Some(g) = generation {
                    decoder_sink.extend(g, audio, true);
                }
            }
        })
    });

    let feeder_state = state.clone();
    let feeder_sink = sink.clone();
    let feeder_growing = growing.clone();
    let id_owned = id.to_owned();
    let feeder = tauri::async_runtime::spawn(async move {
        let result: Result<()> = async {
            let mut received = 0u64;
            while let Some(chunk) = response.chunk().await? {
                received += chunk.len() as u64;
                ensure!(received <= expected, "Preview larger than announced");
                feeder_growing.push(&chunk);
                if !feeder_sink.wanted() {
                    anyhow::bail!("superseded");
                }
            }
            ensure!(received == expected, "Preview download was incomplete");
            feeder_growing.finish();
            let directory = dir(&feeder_state);
            tokio::fs::create_dir_all(&directory).await?;
            write_atomic(&directory, &name, &feeder_growing.snapshot()).await?;
            remember(&feeder_state, &id_owned, &entry)?;
            Ok(())
        }
        .await;
        if let Err(error) = &result {
            feeder_growing.fail(error.to_string());
        }
        result
    });

    let playing = ready_rx.await.unwrap_or(false);
    tracing::info!(target: "preview", id, from_lookup, grant_ms, ttfb_ms, ready_ms = started.elapsed().as_millis() as u64, bytes = expected, playing, "Progressive preview");
    if playing {
        // Finish in the background: the player already has sound.
        tauri::async_runtime::spawn(async move {
            if let Ok(Err(error)) = decoder.await {
                tracing::debug!(%error, "Progressive decode ended early");
            }
            if let Ok(Err(error)) = feeder.await {
                tracing::debug!(%error, "Preview download ended early");
            }
        });
        return Ok(Streamed::Playing);
    }
    // Never started: either superseded, or the decode/download failed.
    let decoded = decoder.await.map_err(|e| anyhow::anyhow!(e.to_string()))?;
    if !sink.wanted() {
        return Ok(Streamed::Superseded);
    }
    let _ = feeder.await;
    decoded.map(|_| Streamed::Superseded)
}

fn remember_origin(state: &State, url: &url::Url) {
    let origin = url.origin().ascii_serialization();
    if state.library.get_value(ORIGIN_KEY).ok().flatten().as_deref() != Some(origin.as_str()) {
        let _ = state.library.set_value(ORIGIN_KEY, &origin);
    }
}

/// Open the CDN connection ahead of the first play (TLS + HTTP/2 handshake), so the
/// first click only pays for the bytes. The pooled connection is then kept alive.
pub async fn preconnect(state: &State) {
    let Some(origin) = state.library.get_value(ORIGIN_KEY).ok().flatten() else { return };
    let Ok(url) = url::Url::parse(&origin) else { return };
    if valid_url(&url) {
        let _ = state.http.head(url).timeout(Duration::from_secs(10)).send().await;
    }
}

/// Least-recently-used eviction by file access/modification time.
fn evict(directory: &std::path::Path, limit: u64) {
    let Ok(read) = std::fs::read_dir(directory) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file().then(|| {
                let used = meta.accessed().or_else(|_| meta.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                (used, meta.len(), e.path())
            })
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    if total <= limit {
        return;
    }
    files.sort_by_key(|f| f.0);
    for (_, size, path) in files {
        if total <= limit * 9 / 10 {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

/// Decode a cached preview into memory for the instant player.
pub fn decode(path: &std::path::Path) -> Result<Audio> {
    // Touch for LRU (atime is often disabled).
    let _ = std::fs::File::options().append(true).open(path).and_then(|f| f.set_modified(SystemTime::now()));
    audio::decode(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eviction_keeps_newest_files_under_limit() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..5u64 {
            let path = dir.path().join(format!("{i}.flac"));
            std::fs::write(&path, vec![0u8; 1000]).unwrap();
            let f = std::fs::File::options().append(true).open(&path).unwrap();
            f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + i)).unwrap();
        }
        evict(dir.path(), 3000);
        let mut left: Vec<String> = std::fs::read_dir(dir.path()).unwrap().flatten()
            .map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["3.flac", "4.flac"]);
    }

    #[test]
    fn only_trusted_https_hosts_and_safe_names() {
        let ok = url::Url::parse("https://preview.r9clubradio.com/previews/v1/ab/abcdef.flac").unwrap();
        assert!(valid_url(&ok));
        assert_eq!(file_name(&ok).unwrap(), "abcdef.flac");
        assert!(!valid_url(&url::Url::parse("http://preview.r9clubradio.com/x.flac").unwrap()));
        assert!(!valid_url(&url::Url::parse("https://evil.example/x.flac").unwrap()));
        assert!(file_name(&url::Url::parse("https://preview.r9clubradio.com/a/..%2Fx").unwrap()).is_err());
    }
}
