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
    let grant = crate::listen_source::playback_grant(state, id).await?;
    let Some(preview) = grant.get("preview").filter(|p| p.is_object()) else {
        return Ok(None);
    };
    let url = url::Url::parse(preview["url"].as_str().context("Preview URL missing")?)?;
    ensure!(valid_url(&url), "Untrusted preview host");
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
        let partial = directory.join(format!("{name}.part"));
        tokio::fs::write(&partial, &bytes).await?;
        tokio::fs::rename(&partial, &path).await?;
    }
    let entry = Entry {
        file: name,
        bytes: expected,
        lufs: preview["lufs"].as_f64(),
        peak: preview["peak"].as_f64(),
    };
    state.library.set_value(&format!("{INDEX_PREFIX}{id}"), &serde_json::to_string(&entry)?)?;
    let library = state.library.clone();
    // Settings → Storage "cache size" (also chosen in first-run setup) bounds the cache.
    let limit = library
        .settings()
        .map(|s| u64::from(s.cache_limit_gb.max(1)) * 1024 * 1024 * 1024)
        .unwrap_or(DEFAULT_LIMIT);
    tauri::async_runtime::spawn_blocking(move || evict(&library.cache_dir().join("previews"), limit));
    Ok(Some((path, entry)))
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
