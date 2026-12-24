//! Desktop delivery: metadata, bounded previews, and one verified original at a time.
use crate::{remote, State};
use anyhow::{ensure, Context, Result};
use r9_cloud_library::{audio, daw::DawLayout, PreparedSample, RenderSpec, Sample};
#[cfg(test)]
use r9_cloud_library::library::hash_file;
use sha2::{Digest, Sha256};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tauri::Emitter;
use tokio::io::AsyncWriteExt;

fn valid_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
        || (id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}
pub fn retire_legacy_previews(library:&r9_cloud_library::Library)->Result<u64>{
    if library.get_value("ram_only_listen_v1")?.as_deref()==Some("1"){return Ok(0);}
    let root=library.cache_dir();ensure!(!root.is_symlink(),"Preview cache cannot be a symlink");
    let mut removed=0;
    for entry in std::fs::read_dir(root)?{
        let entry=entry?;if !entry.file_type()?.is_file(){continue;}
        let name=entry.file_name();let name=name.to_string_lossy();
        let Some(id)=name.strip_prefix("preview_")else{continue;};
        let id=id.strip_suffix(".wav").or_else(||id.strip_suffix(".part")).unwrap_or(id);
        if valid_id(id){let bytes=entry.metadata()?.len();std::fs::remove_file(entry.path())?;removed+=bytes;}
    }
    library.set_value("ram_only_listen_v1","1")?;Ok(removed)
}
fn media_url(state: &State, value: &str) -> Result<url::Url> {
    let url = url::Url::parse(value)?;
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "Media URL contains unexpected credentials"
    );
    if url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|h| h.ends_with(".r2.cloudflarestorage.com"))
    {
        return Ok(url);
    }
    let settings = state.library.settings()?;
    if let Ok(storage) = url::Url::parse(&settings.supabase_url) {
        if url.scheme() == "https" && url.origin() == storage.origin()
            && url.path().starts_with("/storage/v1/object/sign/samplevault-previews/") {
            return Ok(url);
        }
    }
    let base = remote::api_url(&settings, "/v1/catalog")?;
    ensure!(
        url.origin() == base.origin()
            && (url.path().starts_with("/v1/media/")
                || url.path().starts_with("/v1/preset-media/")),
        "Media URL escaped the configured backend"
    );
    Ok(url)
}
fn original_url(value: &str, id: &str, checksum: bool) -> Result<url::Url> {
    let url = url::Url::parse(value)?;
    let path = if checksum { format!("/v1/original/{id}/checksum") } else { format!("/v1/original/{id}") };
    ensure!(remote::valid_media_origin(&url) && url.path() == path,
        "Original URL escaped the configured media service");
    Ok(url)
}

struct DownloadChecksum {
    url: url::Url,
    version: String,
}

pub(crate) async fn transfer(
    state: &State,
    url: &str,
    partial: &Path,
    total: u64,
    hash: &str,
    progress: impl Fn(u64),
    verifying: impl FnOnce(),
) -> Result<()> {
    ensure!(r9_cloud_library::cloud::valid_sha(hash), "Original download checksum is invalid");
    transfer_verified(state, media_url(state,url)?, partial, total, Some(hash), None, false, progress, verifying)
        .await.map(|_| ())
}

async fn transfer_verified(
    state: &State,
    url: url::Url,
    partial: &Path,
    total: u64,
    hash: Option<&str>,
    checksum: Option<DownloadChecksum>,
    scoped: bool,
    progress: impl Fn(u64),
    verifying: impl FnOnce(),
) -> Result<String> {
    ensure!(total > 0 && total <= 512 * 1024 * 1024, "Original download size is invalid");
    let dir = partial.parent().context("Transfer directory is missing")?;
    ensure!(!partial.is_symlink(), "Transfer path cannot be a symlink");
    let mut offset = tokio::fs::metadata(partial)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if offset > total {
        tokio::fs::remove_file(partial).await?;
        offset = 0;
    }
    state.library.ensure_space(dir, total - offset)?;
    let mut digest = Sha256::new();
    if offset > 0 {
        let source = partial.to_path_buf();
        let prefix = offset;
        digest = tauri::async_runtime::spawn_blocking(move || -> Result<Sha256> {
            use std::io::Read;
            let mut file = std::fs::File::open(source)?.take(prefix);
            let mut digest = Sha256::new();
            let mut count = 0;
            let mut buffer = [0u8; 64 * 1024];
            loop {
                let bytes = file.read(&mut buffer)?;
                if bytes == 0 { break; }
                digest.update(&buffer[..bytes]);
                count += bytes as u64;
            }
            ensure!(count == prefix, "Saved download changed before resuming");
            Ok(digest)
        }).await??;
    }
    if offset < total {
        let mut req = state.http.get(url);
        if scoped || offset > 0 {
            req = req.header("Range", format!("bytes={offset}-"));
        }
        let mut response = req.send().await.map_err(|error| error.without_url())?.error_for_status().map_err(|error| error.without_url())?;
        if scoped {
            ensure!(response.status().as_u16() == 206, "Download server did not return a byte range");
        }
        if offset > 0 && response.status().as_u16() != 206 {
            state.library.ensure_space(dir, total)?;
            offset = 0;
            digest = Sha256::new();
        }
        if response.status().as_u16() == 206 {
            let range = response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            ensure!(
                range == format!("bytes {offset}-{}/{total}", total - 1),
                "Download range did not match the saved position"
            );
        }
        let mut options = tokio::fs::OpenOptions::new();
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.write(true)
            .create(true)
            .append(offset > 0)
            .truncate(offset == 0)
            .open(partial)
            .await?;
        ensure!(file.metadata().await?.len() == offset, "Saved download size changed");
        let mut last = std::time::Instant::now();
        loop {
            let chunk = match tokio::time::timeout(STALL, response.chunk()).await {
                Ok(chunk) => chunk.map_err(|error| error.without_url())?,
                Err(_) => {
                    file.sync_all().await.ok();
                    anyhow::bail!("Download stalled; resuming from the saved position");
                }
            };
            let Some(chunk) = chunk else { break };
            offset += chunk.len() as u64;
            ensure!(offset <= total, "Download exceeded its expected size");
            digest.update(&chunk);
            file.write_all(&chunk).await?;
            if last.elapsed() > Duration::from_millis(100) {
                progress(offset);
                last = std::time::Instant::now();
            }
        }
        file.sync_all().await?;
    }
    ensure!(
        offset == total,
        "Download interrupted. Retry to resume from the saved position."
    );
    progress(total);
    verifying();
    let expected = if let Some(hash) = hash {
        hash.to_ascii_lowercase()
    } else {
        let checksum = checksum.context("Original checksum is missing")?;
        let response = state.http.get(checksum.url).timeout(Duration::from_secs(6))
            .send().await.map_err(|error| error.without_url())?;
        if response.status() == reqwest::StatusCode::CONFLICT {
            // A previously complete partial can outlive the server's verified spool.
            tokio::fs::remove_file(partial).await?;
        }
        let manifest = remote::response(response).await?;
        ensure!(manifest["version"] == checksum.version, "Original changed during download");
        manifest["sha256"].as_str().filter(|sha| r9_cloud_library::cloud::valid_sha(sha))
            .context("Original checksum is invalid")?.to_ascii_lowercase()
    };
    let actual = hex::encode(digest.finalize());
    if actual != expected {
        let _ = tokio::fs::remove_file(partial).await;
        anyhow::bail!("Audio integrity check failed; no DAW file was created");
    }
    Ok(expected)
}
/// No data for this long means the connection stalled: stop and resume.
const STALL: Duration = Duration::from_secs(20);
/// Download attempts per drag; each resumes where the last one stopped.
const ATTEMPTS: u64 = 5;

pub async fn prepare_original(app: &tauri::AppHandle, state: &State, id: &str) -> Result<PreparedSample> {
    prepare_selected_original(Some(app), state, id).await
}

/// Largest original fetched ahead of a drag.
const WARM_MAX: u64 = 64 * 1024 * 1024;
/// Downloaded-ahead originals that were never dragged are trimmed to this.
const WARM_KEEP: u64 = 512 * 1024 * 1024;

/// Fetches the original of the sound the user selected, ahead of a drag, into
/// the library's transfer folder (not into a pack folder: nothing appears in
/// the library until the user drags it). A drag then only verifies and moves
/// the file, so it starts at once instead of needing a second try. Skips
/// quietly when another download is running or the file is large.
pub async fn warm_original(state: &State, id: &str) -> Result<()> {
    ensure!(valid_id(id), "Invalid sound ID");
    if ready_original(state, id).await?.is_some() {
        return Ok(());
    }
    let Ok(_guard) = state.download_gate.try_lock() else { return Ok(()) };
    let record = state.library.record(id)?;
    if record.sample.source != "cloud" || record.vault_path.as_ref().is_some_and(|path| path.is_file()) {
        return Ok(());
    }
    let root = state.library.vault_root()?.canonicalize()?;
    receive(None, state, id, &root, false).await?;
    Ok(())
}

async fn prepare_selected_original(app: Option<&tauri::AppHandle>, state: &State, id: &str) -> Result<PreparedSample> {
    let started = std::time::Instant::now();
    ensure!(valid_id(id), "Invalid sound ID");
    if let Some(prepared) = ready_original(state, id).await? {
        tracing::debug!(elapsed_ms=started.elapsed().as_millis(), "DAW original ready from disk");
        return Ok(prepared);
    }
    let _guard = state.download_gate.lock().await;
    if let Some(prepared) = ready_original(state, id).await? {
        return Ok(prepared);
    }
    let record = state.library.record(id)?;
    let library = state.library.clone();
    let id_owned = id.to_owned();
    if record.sample.source != "cloud" {
        return tauri::async_runtime::spawn_blocking(move || library.prepare(&id_owned, &RenderSpec::default())).await?;
    }

    let root = library.vault_root()?.canonicalize()?;
    if let Some(path) = record.vault_path.filter(|path| path.is_file()) {
        // Existing DAW projects can still use the legacy file offline. Resolve
        // the source layout before making a new pack folder for that original.
        let manifest = tokio::time::timeout(Duration::from_secs(4), original_manifest(state, id)).await;
        let Ok(Ok(manifest)) = manifest else {
            return tauri::async_runtime::spawn_blocking(move || library.prepare(&id_owned, &RenderSpec::default())).await?;
        };
        let layout = delivery_layout(&manifest, &record.sample)?;
        let prepared = tauri::async_runtime::spawn_blocking(move || {
            library.copy_legacy_daw_original(&id_owned, &root, &layout, &path, &record.hash)
        }).await??;
        if let Some(app) = app { let _ = app.emit("library-changed", ()); }
        return Ok(prepared);
    }

    let job = format!("download:{id}");
    // The jobs row is bookkeeping (resume after a restart): a busy database
    // must never stop the drag itself.
    if let Err(error) = state.library.connect().and_then(|db| Ok(db.execute(
        "INSERT INTO jobs(id,kind,sample_id,payload,state) VALUES(?1,'store_download',?2,?3,'running')
        ON CONFLICT(id) DO UPDATE SET state='running',error=NULL",
        rusqlite::params![job,id,json!({"id":id}).to_string()],
    )?)) {
        tracing::warn!(%error, "could not record the download job");
    }
    let result = receive_original(app, state, id, &root).await;
    match &result {
        Ok(prepared) => {
            if let Err(error) = state.library.connect().and_then(|db| Ok(db.execute("UPDATE jobs SET state='complete',error=NULL WHERE id=?1", [&job])?)) {
                tracing::warn!(%error, "could not record the finished download");
            }
            emit_transfer(app, id, "ready", prepared.bytes, prepared.bytes);
            if let Some(app) = app { let _ = app.emit("library-changed", ()); }
            tracing::debug!(elapsed_ms=started.elapsed().as_millis(), bytes=prepared.bytes, "DAW download ready");
        }
        Err(error) => {
            let status = if error.is::<r9_cloud_library::daw::DawConflict>() { "failed" } else { "retry" };
            let _ = state.library.connect().and_then(|db| Ok(db.execute(
                "UPDATE jobs SET state=?1,attempts=attempts+1,error=?2 WHERE id=?3",
                rusqlite::params![status, error.to_string(), job],
            )?));
            if let Some(app) = app {
                let _ = app.emit("transfer-progress", json!({"id":id,"state":"error","error":error.to_string()}));
            }
        }
    }
    result
}

async fn ready_original(state: &State, id: &str) -> Result<Option<PreparedSample>> {
    let library = state.library.clone();
    let id = id.to_owned();
    tauri::async_runtime::spawn_blocking(move || library.ready_daw_original(&id)).await?
}

fn emit_transfer(app: Option<&tauri::AppHandle>, id: &str, state: &str, received: u64, total: u64) {
    if let Some(app) = app {
        let _ = app.emit("transfer-progress", json!({"id":id,"state":state,"received":received,"total":total}));
    }
}

async fn original_manifest(state: &State, id: &str) -> Result<Value> {
    remote::request(state, "POST", &format!("/v1/downloads/{id}?delivery=daw"), None).await
}

fn delivery_layout(manifest: &Value, sample: &Sample) -> Result<DawLayout> {
    let product = &manifest["sample"];
    ensure!(product["id"].as_str() == Some(&sample.id), "Download returned a different sound");
    if let Some(path) = manifest.get("dawLayout") {
        return Ok(serde_json::from_value(path.clone())?);
    }
    // The legacy API already sends the indexed folder where available.
    Ok(DawLayout::from_catalog(
        product["packName"].as_str().unwrap_or(&sample.pack),
        product["folderPath"].as_str().unwrap_or(&sample.folder_path),
        product["filename"].as_str().context("Original filename is missing")?,
    ))
}

async fn receive_original(
    app: Option<&tauri::AppHandle>, state: &State, id: &str, root: &Path,
) -> Result<PreparedSample> {
    receive(app, state, id, root, true).await?.context("Could not download original audio")
}

/// Downloads (resuming) and verifies an original. With `finish`, it is then
/// placed in its pack folder; without, it stays verified in the transfer
/// folder for the next drag (`warm_original`).
async fn receive(
    app: Option<&tauri::AppHandle>, state: &State, id: &str, root: &Path, finish: bool,
) -> Result<Option<PreparedSample>> {
    let sample = state.library.record(id)?.sample;
    let mut failure = None;
    for attempt in 0..ATTEMPTS {
        emit_transfer(app, id, "requesting", 0, 0);
        let manifest = original_manifest(state, id).await?;
        let hash = manifest["sha256"].as_str().filter(|hash| r9_cloud_library::cloud::valid_sha(hash));
        let size = manifest["bytes"].as_u64().context("Original size is missing")?;
        let version = manifest["version"].as_str().filter(|value| value.len() <= 256);
        // Old ZIP grants sent an empty version. Their sample ID is versioned and
        // the same signed checksum endpoint still authenticates the bytes.
        ensure!(!manifest.get("dawLayout").is_some_and(|_| version == Some("")), "Original version is missing");
        let checksum = if let Some(value) = manifest["checksumUrl"].as_str() {
            Some(DownloadChecksum {
                url: original_url(value, id, true)?,
                version: version.context("Original version is missing")?.to_owned(),
            })
        } else { None };
        ensure!(hash.is_some() || checksum.is_some(), "Original checksum is missing");
        let layout = delivery_layout(&manifest, &sample)?;
        state.library.daw_destination(root, &layout)?;
        let incoming = r9_cloud_library::cloud::incoming_at(&state.library, root)?;
        if let Some(expected) = hash {
            let library = state.library.clone();
            let (root, layout, id, expected) = (root.to_path_buf(), layout.clone(), id.to_owned(), expected.to_ascii_lowercase());
            if let Some(prepared) = tauri::async_runtime::spawn_blocking(move || {
                library.reuse_daw_destination(&id, &root, &layout, &expected, size)
            }).await?? {
                return Ok(Some(prepared));
            }
        }
        let partial_key = if let Some(hash) = hash {
            hash.to_ascii_lowercase()
        } else {
            hex::encode(Sha256::digest(format!("{id}:{}", version.context("Original version is missing")?)))
        };
        let partial = incoming.join(format!("{partial_key}.part"));
        if !finish && size > WARM_MAX {
            return Ok(None);
        }
        let value = manifest["url"].as_str().context("Original URL is missing")?;
        let scoped = version.is_some();
        let url = if scoped { original_url(value, id, false)? } else { media_url(state, value)? };
        match transfer_verified(
            state, url, &partial, size, hash, checksum, scoped,
            |received| emit_transfer(app, id, "downloading", received, size),
            || emit_transfer(app, id, "verifying", size, size),
        ).await {
            Err(error) => {
                tracing::info!(%error, attempt, "original download attempt failed; the next one resumes");
                failure = Some(error);
                if attempt + 1 < ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(400 * (attempt + 1))).await;
                }
            }
            Ok(_) if !finish => {
                crate::artwork::trim(&incoming, WARM_KEEP, &partial);
                return Ok(None);
            }
            Ok(hash) => {
                emit_transfer(app, id, "preparing", size, size);
                let library = state.library.clone();
                let (root, id) = (root.to_path_buf(), id.to_owned());
                return tauri::async_runtime::spawn_blocking(move || {
                    library.finish_daw_original(&id, &root, &layout, &partial, &hash, size)
                }).await?.map(Some);
            }
        }
    }
    Err(failure.unwrap_or_else(|| anyhow::anyhow!("Could not download original audio")))
}
pub async fn preview(app: &tauri::AppHandle, state: &State, id: &str) -> Result<PathBuf> {
    ensure!(valid_id(id), "Invalid sound ID");
    let _cache = state.preview_gate.read().await;
    static KEYS: std::sync::LazyLock<
        std::sync::Mutex<
            std::collections::HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>,
        >,
    > = std::sync::LazyLock::new(Default::default);
    let key = {
        let mut keys = KEYS.lock().unwrap();
        keys.retain(|_, v| v.strong_count() > 0);
        let key = keys
            .get(id)
            .and_then(std::sync::Weak::upgrade)
            .unwrap_or_else(|| std::sync::Arc::new(tokio::sync::Mutex::new(())));
        keys.insert(id.into(), std::sync::Arc::downgrade(&key));
        key
    };
    let _same_sample = key.lock().await;
    let path = state.library.cache_dir().join(format!("preview_{id}.wav"));
    if path.is_file() && !path.is_symlink() {
        std::fs::File::open(&path)?.set_modified(std::time::SystemTime::now())?;
        return Ok(path);
    }
    let value = remote::request(state, "GET", &format!("/v1/previews/{id}"), None).await?;
    let path = receive_preview(
        state,
        id,
        value["url"].as_str().context("Preview URL is missing")?,
    )
    .await?;
    let _ = app.emit("preview-ready", json!({"id":id}));
    Ok(path)
}
async fn receive_preview(state: &State, id: &str, url: &str) -> Result<PathBuf> {
    ensure!(valid_id(id), "Invalid sound ID");
    let path = state.library.cache_dir().join(format!("preview_{id}.wav"));
    let mut response = state
        .http
        .get(media_url(state, url)?)
        .send()
        .await?
        .error_for_status()?;
    let partial = path.with_extension("part");
    ensure!(
        !partial.is_symlink(),
        "Preview transfer path cannot be a symlink"
    );
    state
        .library
        .ensure_room(&state.library.cache_dir(), 24 * 1024 * 1024)?;
    struct PreviewStaging(PathBuf);
    impl Drop for PreviewStaging {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _staging = PreviewStaging(partial.clone());
    let mut output = tokio::fs::File::create(&partial).await?;
    let mut size = 0u64;
    while let Some(chunk) = response.chunk().await? {
        size += chunk.len() as u64;
        ensure!(
            size <= 24 * 1024 * 1024,
            "Preview exceeds its download limit"
        );
        output.write_all(&chunk).await?;
    }
    output.sync_all().await?;
    drop(output);
    let file = partial.clone();
    tauri::async_runtime::spawn_blocking(move || audio::decode(&file)).await??;
    tokio::fs::rename(&partial, &path).await?;
    state.library.trim_cache(Some(&path))?;
    Ok(path)
}
const CURSOR_KEY: &str = "remote_catalog_cursor";
/// Where an unfinished full sync continues after the app was closed.
const FULL_CURSOR_KEY: &str = "catalog_full_cursor";
/// Raise to make every install read the whole catalog once more, for example
/// when sounds carry something older versions never saved.
const CATALOG_DATA_VERSION: &str = "1";
const VERSION_KEY: &str = "catalog_data_version";
/// The counts (server/here) a full sync ended with. The same difference again is
/// not repaired twice: reading everything did not close it.
const COUNTS_KEY: &str = "catalog_full_counts";
/// Where reading every sound stopped: `{cursor, after, done}`. Present only
/// while a first or full sync is unfinished, so it goes on after a restart.
const SNAPSHOT_KEY: &str = "catalog_snapshot";
/// The last sound whose waveform was filled in. Present while some are missing.
const WAVEFORMS_KEY: &str = "catalog_waveforms_after";

/// What a run over the change feed did.
#[derive(Default)]
struct Pulled {
    cursor: String,
    added: usize,
    changed: usize,
    // Sounds that arrived (new, or back after being removed), by pack.
    arrived: std::collections::BTreeMap<String, Arrival>,
    /// Published sounds on the server; older servers do not say.
    total: Option<u64>,
}

fn sync_progress(app: Option<&tauri::AppHandle>, done: usize, total: Option<u64>, active: bool) {
    if let Some(app) = app {
        let _ = app.emit("catalog-progress", json!({"done": done, "total": total, "active": active}));
    }
}

/// Bring the library up to date. Normally that is what changed since the last
/// sync; the whole catalog is read again when `full` is asked for, when this
/// install predates [`CATALOG_DATA_VERSION`], or when the number of sounds here
/// does not match the server's.
pub async fn sync_catalog(state: &State, app: Option<&tauri::AppHandle>, full: bool) -> Result<Value> {
    let _guard = state.catalog_gate.lock().await;
    let library = &state.library;
    let cursor = library.get_value(CURSOR_KEY)?;
    let initial = cursor.is_none();
    if initial {
        // Starting from nothing reads everything anyway.
        library.set_value(VERSION_KEY, CATALOG_DATA_VERSION)?;
        library.delete_value(FULL_CURSOR_KEY)?;
    }
    let outdated = library.get_value(VERSION_KEY)?.as_deref() != Some(CATALOG_DATA_VERSION);
    if full || outdated {
        return full_sync(state, app).await;
    }
    if initial {
        let read = snapshot(state, app, &mut Default::default()).await;
        sync_progress(app, 0, None, false);
        if let Some((pulled, _)) = read? {
            snapshot_done(library, &pulled.cursor)?;
            return finish_sync(state, pulled, Some("Library connected")).await;
        }
    }
    let pulled = pull(state, app, cursor.unwrap_or_default(), CURSOR_KEY, initial, None).await;
    sync_progress(app, 0, None, false);
    let pulled = pulled?;
    // Compare only when nothing was arriving, so a pack being published right
    // now does not look like a gap.
    if let Some(total) = pulled.total.filter(|_| pulled.changed == 0) {
        let here = library.cloud_sample_count()?;
        if here != total && library.get_value(COUNTS_KEY)?.as_deref() != Some(&format!("{total}/{here}")) {
            tracing::info!(total, here, "Library is incomplete; reading the whole catalog");
            return full_sync(state, app).await;
        }
    }
    finish_sync(state, pulled, initial.then_some("Library connected")).await
}

/// Read every sound again. Favorites and downloaded files stay as they are.
async fn full_sync(state: &State, app: Option<&tauri::AppHandle>) -> Result<Value> {
    let library = &state.library;
    let mut seen = std::collections::HashSet::new();
    let read = snapshot(state, app, &mut seen).await;
    sync_progress(app, 0, None, false);
    if let Some((mut pulled, complete)) = read? {
        if complete && !seen.is_empty() {
            pulled.changed += library.retire_cloud_samples(&seen)?;
        }
        let here = library.cloud_sample_count()?;
        library.set_value(VERSION_KEY, CATALOG_DATA_VERSION)?;
        if let Some(total) = pulled.total {
            library.set_value(COUNTS_KEY, &format!("{total}/{here}"))?;
        }
        snapshot_done(library, &pulled.cursor)?;
        return finish_sync(state, pulled, Some("Library completed")).await;
    }
    let resumed = library.get_value(FULL_CURSOR_KEY)?.filter(|cursor| !cursor.is_empty());
    let complete = resumed.is_none();
    let pulled = pull(state, app, resumed.unwrap_or_default(), FULL_CURSOR_KEY, true, Some(&mut seen)).await;
    sync_progress(app, 0, None, false);
    let mut pulled = pulled?;
    // Only a run that saw the whole catalog can tell what is gone from it.
    if complete && !seen.is_empty() {
        pulled.changed += library.retire_cloud_samples(&seen)?;
    }
    let here = library.cloud_sample_count()?;
    library.set_value(CURSOR_KEY, &pulled.cursor)?;
    library.set_value(VERSION_KEY, CATALOG_DATA_VERSION)?;
    if let Some(total) = pulled.total {
        library.set_value(COUNTS_KEY, &format!("{total}/{here}"))?;
    }
    library.delete_value(FULL_CURSOR_KEY)?;
    finish_sync(state, pulled, Some("Library completed")).await
}

/// Write one published sound, keeping what belongs to this computer (favorite,
/// downloaded file). `complete` is false for a snapshot entry, which has no
/// waveform: the one already here stays. Returns whether the sound is new.
fn save_sound(
    library: &r9_cloud_library::Library,
    tx: &rusqlite::Transaction<'_>,
    product: &Value,
    id: &str,
    complete: bool,
    arrived: &mut std::collections::BTreeMap<String, Arrival>,
) -> Result<bool> {
    // Most sounds of a first sync are new: skip the full lookup for those.
    let known: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM samples WHERE id=?1)", [id], |r| r.get(0))?;
    let existing = if known { library.record(id).ok() } else { None };
    let fresh = existing.is_none();
    let returned = existing.as_ref().is_some_and(|r| r.sample.cloud_state == "removed");
    let mut sample = existing
        .as_ref()
        .map(|v| v.sample.clone())
        .unwrap_or_else(|| Sample {
            id: id.into(),
            name: String::new(),
            filename: String::new(),
            pack: String::new(),
            pack_id: String::new(),
            pack_series_id: String::new(),
            pack_series_name: String::new(),
            pack_genre: String::new(),
            pack_product: String::new(),
            folder_path: String::new(),
            cover_asset_id: None,
            category_ids: vec![],
            instrument: "Other".into(),
            genre: "Uncategorized".into(),
            kind: "Loop".into(),
            bpm: None,
            key: None,
            duration: 0.,
            sample_rate: 0,
            channels: 0,
            bytes: 0,
            tags: vec![],
            waveform: vec![],
            waveform_envelope: None,
            waveform_v3: None,
            waveform_duration: None,
            features: vec![],
            favorite: false,
            source: "cloud".into(),
            local_available: false,
            ready: false,
            color: r9_cloud_library::library::color_for(id),
            cloud_state: "online".into(),
            analysis_state: "pending".into(),
            // The whole catalog arrives in no particular order: its own
                // dates put the newest packs first. News is dated as it comes.
                created_at: product["createdAt"].as_i64().filter(|_| !complete)
                    .unwrap_or_else(|| chrono::Utc::now().timestamp_millis()),
        });
    sample.name = product["name"].as_str().unwrap_or("Sound").into();
    sample.filename = product["filename"].as_str().unwrap_or("sample.wav").into();
    sample.pack = product["packName"]
        .as_str()
        .unwrap_or("Cloud library")
        .into();
    sample.pack_id = product["packId"].as_str().unwrap_or("").into();
    sample.pack_series_id = product["packSeriesId"]
        .as_str()
        .unwrap_or(&sample.pack_id)
        .into();
    sample.pack_series_name = product["packSeriesName"]
        .as_str()
        .unwrap_or(&sample.pack)
        .into();
    sample.pack_product = product["packProduct"].as_str().unwrap_or("").into();
    sample.folder_path = product["folderPath"].as_str().unwrap_or("").into();
    sample.tags = serde_json::from_value(product["tags"].clone()).unwrap_or_default();
    sample.cover_asset_id = product["coverAssetId"].as_str().map(str::to_owned);
    sample.category_ids = product["categoryIds"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    sample.instrument = product["instrument"].as_str().unwrap_or("Other").into();
    sample.genre = product["genre"].as_str().unwrap_or("Uncategorized").into();
    sample.pack_genre = product["packGenre"].as_str().unwrap_or_default().into();
    sample.kind = product["kind"].as_str().unwrap_or("Loop").into();
    if existing.as_ref().is_none_or(|r| r.vault_path.is_none()) {
        sample.duration = product["duration"].as_f64().unwrap_or(0.);
        sample.bpm = product["bpm"].as_f64();
        sample.key = product["key"].as_str().map(str::to_owned);
        if complete {
            sample.waveform =
                serde_json::from_value(product["waveform"].clone()).unwrap_or_default();
            sample.waveform_duration = product["waveformDuration"].as_f64();
        }
    }
    if complete {
        sample.waveform_envelope = product["waveformEnvelope"].as_str().map(str::to_owned);
        sample.waveform_v3 = serde_json::from_value(product["waveformV3"].clone()).unwrap_or_default();
    }
    if complete && sample.waveform_envelope.is_some() {
        sample.waveform_duration = product["waveformDuration"].as_f64();
    }
    if existing.as_ref().is_none_or(|r| r.vault_path.is_none()) {
        sample.analysis_state = product["analysisState"]
            .as_str()
            .unwrap_or(if sample.waveform.is_empty() {
                "pending"
            } else {
                "ready"
            })
            .into();
    }
    sample.bytes = product["bytes"].as_u64().unwrap_or(sample.bytes);
    if sample.cloud_state == "removed" {
        sample.cloud_state = "online".into();
    }
    sample.tags = serde_json::from_value(product["tags"].clone()).unwrap_or_default();
    tx.execute("INSERT INTO samples VALUES(?1,?2,?3,'','cloud',NULL,?4,0) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload",rusqlite::params![id,format!("remote:{id}"),serde_json::to_string(&sample)?,sample.bytes as i64])?;
    if fresh || returned {
        let entry = arrived.entry(sample.pack.clone()).or_default();
        entry.count += 1;
        entry.pack_id = sample.pack_id.clone();
        if entry.cover_asset_id.is_none() {
            entry.cover_asset_id = sample.cover_asset_id.clone();
        }
    }
    Ok(fresh)
}

/// One page of catalog metadata. The catalog is public: paging must not wait for
/// Keychain/session access. A page that fails in passing is asked for again, so
/// a hiccup does not end a first sync halfway. `None`: the server has no such route.
async fn catalog_page(state: &State, path: &str) -> Result<Option<Value>> {
    let mut wait = [1u64, 3].into_iter();
    loop {
        let settings = state.library.settings()?;
        let url = remote::api_url(&settings, path)?;
        let sent = state.http.get(url).header(reqwest::header::ACCEPT_ENCODING, "gzip").send().await;
        let passing = match &sent {
            Ok(response) => response.status().is_server_error() || response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS,
            Err(_) => true,
        };
        let result = match sent {
            Ok(response) if response.status() == reqwest::StatusCode::NOT_FOUND => return Ok(None),
            Ok(response) => remote::response(response).await,
            Err(error) => Err(anyhow::Error::from(error).context("Cannot refresh catalog metadata")),
        };
        match (result, passing.then(|| wait.next()).flatten()) {
            (Err(error), Some(seconds)) => {
                tracing::debug!(%error, "Catalog page failed; trying again");
                tokio::time::sleep(Duration::from_secs(seconds)).await;
            }
            (result, _) => return result.map(Some),
        }
    }
}

/// Read every published sound, page by page, from where the last run stopped.
/// `seen` is only complete when the run started from the beginning; the second
/// value tells. `None`: the server is older and only has the change feed.
async fn snapshot(
    state: &State,
    app: Option<&tauri::AppHandle>,
    seen: &mut std::collections::HashSet<String>,
) -> Result<Option<(Pulled, bool)>> {
    let stored: Value = state.library.get_value(SNAPSHOT_KEY)?
        .and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let mut cursor = stored["cursor"].as_str().map(str::to_owned);
    let mut after = stored["after"].as_str().unwrap_or_default().to_owned();
    let mut done = stored["done"].as_u64().unwrap_or(0) as usize;
    let from_start = after.is_empty();
    let mut pulled = Pulled::default();
    for page in 0usize.. {
        let path = format!("/v1/catalog/snapshot?after={}{}",
            url::form_urlencoded::byte_serialize(after.as_bytes()).collect::<String>(),
            if page == 0 { "&total=1" } else { "" });
        let Some(result) = catalog_page(state, &path).await? else {
            return Ok(None);
        };
        let samples = result["samples"].as_array().context("Catalog list is missing")?;
        let next = result["after"].as_str().context("Catalog position missing")?.to_owned();
        let more = result["hasMore"] == true;
        ensure!(!more || next > after, "Catalog list does not move forward");
        // The feed is followed from before the first page.
        let start = match &cursor {
            Some(cursor) => cursor.clone(),
            None => result["cursor"].as_str().context("Catalog cursor missing")?.to_owned(),
        };
        done += samples.len();
        let mut db = state.library.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for product in samples {
            let Some(id) = product["id"].as_str().filter(|id| valid_id(id)) else {
                tracing::warn!("Skipped a catalog entry without a valid ID");
                continue;
            };
            seen.insert(id.to_owned());
            pulled.added += usize::from(save_sound(&state.library, &tx, product, id, false, &mut pulled.arrived)?);
            pulled.changed += 1;
        }
        tx.execute("INSERT INTO settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [SNAPSHOT_KEY, &json!({"cursor":start,"after":next,"done":done}).to_string()])?;
        tx.commit()?;
        pulled.total = result["total"].as_u64().or(pulled.total);
        cursor = Some(start);
        after = next;
        sync_progress(app, done, pulled.total, true);
        // Sounds show up while the rest is still coming.
        if let Some(app) = app.filter(|_| page % 6 == 0) {
            let _ = app.emit("library-changed", ());
        }
        if !more {
            break;
        }
    }
    pulled.cursor = cursor.unwrap_or_default();
    Ok(Some((pulled, from_start)))
}

/// Remember that the whole snapshot is in; only waveforms are left to fetch.
fn snapshot_done(library: &r9_cloud_library::Library, cursor: &str) -> Result<()> {
    library.set_value(CURSOR_KEY, cursor)?;
    library.set_value(WAVEFORMS_KEY, "")?;
    library.delete_value(SNAPSHOT_KEY)
}

/// The second half of a first sync, in the background: the waveform of every
/// sound that has none yet, then the pack covers. Goes on where it stopped.
pub async fn complete_library(app: Option<tauri::AppHandle>, state: State) {
    static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if app.is_some() && RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // Covers first: they are what an opened pack lacks at a glance.
    match crate::presets::keep_covers(&state).await {
        Ok(kept) if kept > 0 => {
            if let Some(app) = &app {
                let _ = app.emit("library-changed", ());
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(%error, "Pack covers were not kept"),
    }
    if let Err(error) = fill_waveforms(app.as_ref(), &state).await {
        tracing::debug!(%error, "Waveforms go on after the next connection");
    }
    if app.is_some() {
        RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Save a page of waveforms with where it ends (`None`: that was the last one).
fn save_waveforms(library: &r9_cloud_library::Library, page: &Value, next: Option<&str>) -> Result<()> {
    let mut db = library.connect()?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    {
        // A sound the change feed brought meanwhile already has its waveform.
        let mut save = tx.prepare("UPDATE samples SET payload=json_set(payload,'$.waveformV3',json(?2),'$.waveformDuration',?3,
            '$.duration',CASE WHEN vault_path IS NULL THEN ?4 ELSE json_extract(payload,'$.duration') END)
            WHERE id=?1 AND json_extract(payload,'$.waveformV3') IS NULL")?;
        for item in page["waveforms"].as_array().context("Waveform list is missing")? {
            // Checked as the type it is read back as: a bad one is left out.
            let (Some(id), Ok(Some(waveform)), Some(coverage), Some(duration)) = (item["id"].as_str(),
                serde_json::from_value::<Option<r9_cloud_library::WaveformSummary>>(item["waveformV3"].clone()),
                item["waveformDuration"].as_f64(), item["duration"].as_f64()) else { continue };
            save.execute(rusqlite::params![id, serde_json::to_string(&waveform)?, coverage, duration])?;
        }
    }
    if let Some(next) = next {
        tx.execute("INSERT INTO settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [WAVEFORMS_KEY, next])?;
    } else {
        tx.execute("DELETE FROM settings WHERE key=?1", [WAVEFORMS_KEY])?;
    }
    tx.commit()?;
    Ok(())
}

async fn fill_waveforms(app: Option<&tauri::AppHandle>, state: &State) -> Result<()> {
    let library = &state.library;
    let Some(mut after) = library.get_value(WAVEFORMS_KEY)? else { return Ok(()) };
    for page in 0usize.. {
        let path = format!("/v1/catalog/snapshot?fields=waveforms&after={}",
            url::form_urlencoded::byte_serialize(after.as_bytes()).collect::<String>());
        let Some(result) = catalog_page(state, &path).await? else { return Ok(()) };
        let next = result["after"].as_str().context("Waveform position missing")?.to_owned();
        let more = result["hasMore"] == true;
        ensure!(!more || next > after, "Waveform list does not move forward");
        save_waveforms(library, &result, more.then_some(next.as_str()))?;
        after = next;
        if let Some(app) = app.filter(|_| page % 8 == 0 || !more) {
            refresh_facets(library).await;
            let _ = app.emit("library-changed", ());
        }
        if !more {
            break;
        }
    }
    Ok(())
}

/// Follow the change feed from `cursor` to its end, saving each page together
/// with its cursor under `cursor_key`.
async fn pull(
    state: &State,
    app: Option<&tauri::AppHandle>,
    mut cursor: String,
    cursor_key: &str,
    everything: bool,
    mut seen: Option<&mut std::collections::HashSet<String>>,
) -> Result<Pulled> {
    let mut added = 0usize;
    let mut changed = 0usize;
    let mut arrived: std::collections::BTreeMap<String, Arrival> = Default::default();
    let mut total = None;
    let mut done = 0usize;
    let mut pages = 0usize;
    let here = state.library.cloud_sample_count()?;
    let mut everything = everything;
    loop {
        let query = {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query.append_pair("cursor", &cursor);
            if pages == 0 {
                query.append_pair("total", "1");
            }
            query.finish()
        };
        let result = catalog_page(state, &format!("/v1/catalog/changes?{query}")).await?
            .context("The server has no catalog")?;
        let events = result["events"]
            .as_array()
            .context("Catalog change list is missing")?;
        let mut db = state.library.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for event in events {
            if event["action"] == "remove" {
                if let Some(id) = event["id"].as_str() {
                    tx.execute("UPDATE samples SET payload=json_set(payload,'$.cloudState','removed') WHERE id=?1 AND json_extract(payload,'$.source')='cloud'",[id])?;
                    if event["hiddenByOwner"] == true {
                        tx.execute("UPDATE samples SET payload=json_set(payload,'$.ownerHidden',1) WHERE id=?1",[id])?;
                    }
                    changed += 1;
                }
                continue;
            }
            let product = &event["sample"];
            // One unreadable entry must not keep every later sound out.
            let Some(id) = product["id"].as_str().filter(|id| valid_id(id)) else {
                tracing::warn!("Skipped a catalog entry without a valid ID");
                continue;
            };
            if let Some(seen) = seen.as_mut() {
                seen.insert(id.to_owned());
            }
            added += usize::from(save_sound(&state.library, &tx, product, id, true, &mut arrived)?);
            changed += 1;
        }
        cursor = result["cursor"]
            .as_str()
            .context("Catalog cursor missing")?
            .into();
        tx.execute("INSERT INTO settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[cursor_key, &cursor])?;
        tx.commit()?;
        total = result["total"].as_u64().or(total);
        // A first sync an older version left halfway goes on here: show that.
        if pages == 0 && !everything && total.is_some_and(|total| here + 500 < total) {
            everything = true;
            done = here as usize;
        }
        done += events.len();
        if everything {
            sync_progress(app, done, total, true);
            // Sounds show up while the rest is still coming.
            if let Some(app) = app.filter(|_| pages % 8 == 0) {
                let _ = app.emit("library-changed", ());
            }
        }
        pages += 1;
        if result["hasMore"] != true {
            break;
        }
    }
    Ok(Pulled { cursor, added, changed, arrived, total })
}

/// Tell the user what arrived. After reading everything that is one line under
/// `summary`, not a card per pack.
async fn finish_sync(state: &State, pulled: Pulled, summary: Option<&str>) -> Result<Value> {
    let Pulled { cursor, added, changed, arrived, .. } = pulled;
    let catalog = r9_cloud_library::cloud::Catalog::new(state.library.clone())?;
    let mut packs = Vec::new();
    let mut notified = false;
    if let Some(title) = summary {
        if added > 0 {
            catalog.notify(title, &format!("{added} sounds added to your library"), "", "")?;
            notified = true;
        }
        catalog.remember_packs()?;
    } else {
        for (pack, arrival) in &arrived {
            // A pack whose every sound just arrived is a new pack. A pack
            // published in batches is announced by its first batch only.
            let total = state.library.pack_sample_count(pack)?;
            let new_pack = total <= arrival.count;
            if !catalog.notify_pack(&arrival.pack_id, pack, total, new_pack)? {
                continue;
            }
            notified = true;
            packs.push(json!({
                "pack": pack,
                "packId": arrival.pack_id,
                "count": arrival.count,
                "newPack": new_pack,
                "coverAssetId": arrival.cover_asset_id,
            }));
        }
    }
    if changed > 0 {
        refresh_facets(&state.library).await;
    }
    Ok(json!({"added":added,"changed":changed,"cursor":cursor,"packs":packs,"notified":notified}))
}

#[derive(Default)]
struct Arrival {
    count: usize,
    pack_id: String,
    cover_asset_id: Option<String>,
}

#[derive(Default)]
struct EventDecoder {
    buffer: String,
}
impl EventDecoder {
    fn push(&mut self, chunk: &[u8]) -> Result<usize> {
        self.buffer.push_str(std::str::from_utf8(chunk)?);
        ensure!(
            self.buffer.len() < 65536,
            "Catalog event exceeded its size limit"
        );
        let mut count = 0;
        while let Some(end) = self.buffer.find("\n\n") {
            let block = self.buffer[..end].to_owned();
            self.buffer.drain(..end + 2);
            if block.lines().any(|line| line.trim() == "event: catalog") {
                count += 1;
            }
        }
        Ok(count)
    }
}
pub fn catalog_failure_status(error: &anyhow::Error) -> &'static str {
    if error
        .downcast_ref::<reqwest::Error>()
        .is_some_and(|error| error.status().is_none())
    {
        "offline"
    } else {
        "unavailable"
    }
}

/// Tell the app what a catalog sync brought: the library changed, the bell
/// has news, and which packs just arrived (for the new-pack card).
pub fn announce(app: &tauri::AppHandle, result: &Value) {
    if result["changed"].as_u64().unwrap_or(0) > 0 {
        let _ = app.emit("library-changed", ());
    }
    // The bell only lights up for something new to read.
    if result["notified"] == true {
        let _ = app.emit("cloud-notification", ());
    }
    if result["packs"].as_array().is_some_and(|p| !p.is_empty()) {
        let _ = app.emit("packs-arrived", result["packs"].clone());
    }
}

/// After a catalog sync: sort the new sounds into categories first (Kick,
/// Snare, ...), then tell the app. A first sync brings every sound at once;
/// searches skip classifying that many inline, so without this the category
/// filters stayed empty until the next reconnect (a fresh Windows install).
pub async fn after_sync(app: &tauri::AppHandle, library: &r9_cloud_library::Library, result: &Value) {
    if result["changed"].as_u64().unwrap_or(0) > 0 && refresh_facets(library).await {
        let _ = app.emit("library-changed", ());
    }
    announce(app, result);
}

async fn refresh_facets(library: &r9_cloud_library::Library) -> bool {
    // The library can be busy (covers, waveforms, another sync): retry a few
    // times instead of leaving the sound types empty until the next change.
    for attempt in 0..3u64 {
        let task = library.clone();
        match tauri::async_runtime::spawn_blocking(move || task.classify_pending()).await {
            Ok(Ok(count)) => return count > 0,
            Ok(Err(error)) => tracing::warn!(%error, attempt, "Catalog classification deferred"),
            Err(error) => tracing::warn!(%error, attempt, "Catalog classification task failed"),
        }
        tokio::time::sleep(std::time::Duration::from_secs(3 * (attempt + 1))).await;
    }
    false
}

pub async fn watch_catalog(app: tauri::AppHandle, state: State) {
    let mut failures = 0;
    loop {
        let mut connected_at = None;
        let result: Result<()> = async {
            if refresh_facets(&state.library).await {
                let _ = app.emit("library-changed", ());
            }
            let initial = sync_catalog(&state, Some(&app), false).await?;
            after_sync(&app, &state.library, &initial).await;
            // The rest comes in the background; new sounds need not wait for it.
            tauri::async_runtime::spawn(complete_library(Some(app.clone()), state.clone()));
            let settings = state.library.settings()?;
            let url = remote::api_url(&settings, "/v1/events")?;
            let client = reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .read_timeout(Duration::from_secs(45))
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let mut request = client.get(url).header("Accept", "text/event-stream");
            if let Some(cursor) = state.library.get_value("remote_catalog_cursor")? {
                request = request.header("Last-Event-ID", cursor);
            }
            let mut response = request.send().await?.error_for_status()?;
            connected_at = Some(std::time::Instant::now());
            let _ = app.emit("catalog-status", json!({"status":"online"}));
            let mut decoder = EventDecoder::default();
            while let Some(chunk) = response.chunk().await? {
                if state.library.settings()?.api_url != settings.api_url {
                    break;
                }
                if decoder.push(&chunk)? > 0 {
                    let result = sync_catalog(&state, Some(&app), false).await?;
                    after_sync(&app, &state.library, &result).await;
                    if result["changed"].as_u64().unwrap_or(0) > 0 {
                        tauri::async_runtime::spawn(complete_library(Some(app.clone()), state.clone()));
                    }
                }
            }
            Ok(())
        }
        .await;
        let status = result
            .as_ref()
            .err()
            .map(catalog_failure_status)
            .unwrap_or("offline");
        let _ = app.emit("catalog-status", json!({ "status": status }));
        if let Err(error) = result {
            tracing::debug!(%error,"Live catalog reconnecting");
            // Pages saved before the failure still get their sound types now.
            if refresh_facets(&state.library).await {
                let _ = app.emit("library-changed", ());
            }
        }
        if connected_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(30)) {
            failures = 0;
        }
        let delay = (5u64 << failures).min(60);
        failures = (failures + 1).min(4);
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_cleanup_only_removes_generated_previews_and_keeps_vault(){
        let temp=tempfile::tempdir().unwrap();let library=r9_cloud_library::Library::open(r9_cloud_library::LibraryConfig{data_dir:temp.path().join("data"),music_dir:temp.path().join("music"),min_free_bytes:0}).unwrap();
        let generated=library.cache_dir().join(format!("preview_{}.wav","a".repeat(64)));std::fs::write(&generated,b"cached").unwrap();
        let unrelated=library.cache_dir().join("keep.wav");std::fs::write(&unrelated,b"keep").unwrap();
        let original=library.config.music_dir.join("Original.WAV");std::fs::write(&original,b"original").unwrap();
        assert_eq!(retire_legacy_previews(&library).unwrap(),6);assert!(!generated.exists());assert!(unrelated.exists());assert!(original.exists());assert_eq!(retire_legacy_previews(&library).unwrap(),0);
    }
    #[test]
    fn sse_chunks_are_reassembled() {
        let mut d = EventDecoder::default();
        assert_eq!(d.push(b"event: cat").unwrap(), 0);
        assert_eq!(
            d.push(b"alog\nid: 1\ndata: {}\n\n: keepalive\n\n").unwrap(),
            1
        );
        assert_eq!(
            d.push(b"event: catalog\ndata: 2\n\nevent: catalog\ndata: 3\n\n")
                .unwrap(),
            2
        );
    }
    #[test]
    fn ids_are_bounded() {
        assert!(!valid_id("../private"));
        assert!(valid_id(&"a".repeat(64)));
    }
}

// Only resume downloads the user already requested; catalog entries never enqueue originals.
pub async fn resume_requested(app: tauri::AppHandle, state: State) {
    loop {
        if let Ok(session) = remote::session(&state).await {
            if session["accessStatus"] == "active" {
                let ids:Vec<String>=(||->Result<_>{let db=state.library.connect()?;let mut st=db.prepare("SELECT sample_id FROM jobs WHERE kind='store_download' AND state IN ('running','retry') AND attempts<3 ORDER BY rowid LIMIT 10")?;let rows=st.query_map([],|r|r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(rows)})().unwrap_or_default();
                let preset_ids:Vec<String>=(||->Result<_>{let db=state.library.connect()?;let mut st=db.prepare("SELECT sample_id FROM jobs WHERE kind='preset_download' AND state IN ('running','retry') AND attempts<3 LIMIT 10")?;let rows=st.query_map([],|r|r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(rows)})().unwrap_or_default();
                for id in preset_ids {
                    let _ = crate::presets::ensure_local(&app, &state, &id).await;
                }
                for id in ids {
                    if let Err(e) = prepare_original(&app, &state, &id).await {
                        tracing::debug!(%e,"Requested original will retry");
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}

#[cfg(test)]
pub(crate) mod transfer_tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[tokio::test]
    async fn catalog_distinguishes_backend_failure_from_connection_failure() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.read(&mut [0; 2048]).await.unwrap();
            let body = r#"{"code":"DATABASE_ERROR","error":"Please retry."}"#;
            let response = format!(
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let client = remote::client();
        let url = format!("http://{address}/v1/catalog/changes");
        let response = client.get(&url).send().await.unwrap();
        let failure = remote::response(response).await.unwrap_err();
        assert_eq!(catalog_failure_status(&failure), "unavailable");
        server.await.unwrap();

        let failure = client.get(&url).send().await.unwrap_err();
        assert_eq!(catalog_failure_status(&failure.into()), "offline");
    }

    pub(crate) fn state(temp: &tempfile::TempDir, port: u16) -> State {
        let library = r9_cloud_library::Library::open(r9_cloud_library::LibraryConfig {
            data_dir: temp.path().join("data"),
            music_dir: temp.path().join("music"),
            min_free_bytes: 0,
        })
        .unwrap();
        let mut settings = library.settings().unwrap();
        settings.api_url = format!("http://127.0.0.1:{port}");
        library.save_settings(&settings).unwrap();
        State {
            library,
            player: crate::playback::Player::new(),
            http: remote::client(),
            download_gate: Arc::new(tokio::sync::Mutex::new(())),
            preview_gate: Arc::new(tokio::sync::RwLock::new(())),
            catalog_gate: Arc::new(tokio::sync::Mutex::new(())),
            drag: Arc::new(std::sync::Mutex::new(None)),
        }
    }
    #[tokio::test]
    #[ignore = "requires an active Dev owner session and user-selected live test samples"]
    async fn live_selected_originals_verify_paths_and_report_timings() {
        let config = r9_cloud_library::env::var_os("DAW_TEST_SAMPLES").expect("Provide test sample metadata");
        let samples: Vec<(String, Sample)> = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
        assert!(!samples.is_empty() && samples.len() <= 12);
        let scratch = tempfile::tempdir().unwrap();
        let state = state(&scratch, 18787);
        let location = scratch.path().join("DAW");
        std::fs::create_dir(&location).unwrap();
        let root = PathBuf::from(state.library.choose_vault(&location).unwrap());
        for (label, sample) in samples {
            state.library.connect().unwrap().execute(
                "INSERT INTO samples VALUES (?1,?2,?3,'','cloud',NULL,?4,0)",
                rusqlite::params![sample.id, format!("remote:{}", sample.id), serde_json::to_string(&sample).unwrap(), sample.bytes],
            ).unwrap();
            let started = std::time::Instant::now();
            let original = prepare_selected_original(None, &state, &sample.id).await.unwrap();
            let cold = started.elapsed();
            let path = Path::new(&original.path);
            assert!(path.starts_with(&root));
            assert_eq!(path.file_name().unwrap().to_str().unwrap(), sample.filename);
            assert_eq!(hash_file(path).unwrap(), original.sha256);
            assert_eq!(original.bytes, sample.bytes);

            let mut settings = state.library.settings().unwrap();
            let api = settings.api_url.clone();
            settings.api_url = "http://127.0.0.1:1".into();
            state.library.save_settings(&settings).unwrap();
            let started = std::time::Instant::now();
            let reuse = prepare_selected_original(None, &state, &sample.id).await.unwrap();
            let warm = started.elapsed();
            assert_eq!(reuse.path, original.path);
            settings.api_url = api;
            state.library.save_settings(&settings).unwrap();

            println!("{label} | {} bytes | cold={} ms | warm={} ms | {}", original.bytes,
                cold.as_millis(), warm.as_millis(), path.strip_prefix(&root).unwrap().display());
        }
        assert_eq!(state.library.stats().unwrap().staging_bytes, 0);
    }

    #[tokio::test]
    async fn interrupted_transfer_resumes_only_remaining_bytes_and_verifies_hash() {
        let t = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let data: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
        let digest = hex::encode(Sha256::digest(&data));
        let (cut, disconnected) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let mut disconnected = Some(disconnected);
            for round in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut req = [0u8; 4096];
                let n = socket.read(&mut req).await.unwrap();
                let request = String::from_utf8_lossy(&req[..n]).to_lowercase();
                if round == 0 {
                    assert!(!request.contains("range:"));
                    socket
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 4096\r\nConnection: close\r\n\r\n",
                        )
                        .await
                        .unwrap();
                    socket.write_all(&data[..1024]).await.unwrap();
                    socket.flush().await.unwrap();
                    // Cut the connection only after the receiver persisted this chunk.
                    // An immediate close can discard all body bytes before Hyper yields them.
                    disconnected.take().unwrap().await.unwrap();
                } else {
                    assert!(request.contains("range: bytes=1024-"));
                    socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 3072\r\nContent-Range: bytes 1024-4095/4096\r\nConnection: close\r\n\r\n").await.unwrap();
                    socket.write_all(&data[1024..]).await.unwrap();
                }
            }
        });
        let state = state(&t, port);
        let dir = r9_cloud_library::cloud::incoming(&state.library).unwrap();
        let part = dir.join("selected.part");
        let url = url::Url::parse(&format!(
            "http://127.0.0.1:{port}/v1/media/selected/original"
        ))
        .unwrap();
        let persisted = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    if tokio::fs::metadata(&part)
                        .await
                        .is_ok_and(|m| m.len() == 1024)
                    {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            cut.send(()).unwrap();
        };
        let (result, _) = tokio::join!(
            transfer(&state, url.as_str(), &part, 4096, &digest, |_| {}, || {
                panic!("An incomplete transfer must not enter verification");
            }),
            persisted
        );
        assert!(result.is_err());
        assert_eq!(std::fs::metadata(&part).unwrap().len(), 1024);
        let downloaded = std::cell::Cell::new(0);
        transfer(&state, url.as_str(), &part, 4096, &digest, |bytes| downloaded.set(bytes), || {
            assert_eq!(downloaded.get(), 4096);
        })
            .await
            .unwrap();
        assert_eq!(hash_file(&part).unwrap(), digest);
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 1);
        assert_eq!(state.library.stats().unwrap().vault_bytes, 0);
        server.await.unwrap();
    }
    #[tokio::test]
    async fn checksum_failure_discards_corrupt_partial() {
        let t = tempfile::tempdir().unwrap();
        let state = state(&t, 8787);
        let dir = r9_cloud_library::cloud::incoming(&state.library).unwrap();
        let part = dir.join("bad.part");
        std::fs::write(&part, b"bad").unwrap();
        assert!(transfer(
            &state,
            "http://127.0.0.1:8787/v1/media/selected/original",
            &part,
            3,
            &"0".repeat(64),
            |_| {},
            || {},
        )
        .await
        .is_err());
        assert!(!part.exists());
    }
    #[test]
    fn signed_media_cannot_escape_the_api_origin_or_use_embedded_credentials() {
        let t = tempfile::tempdir().unwrap();
        let state = state(&t, 8787);

        assert!(media_url(
            &state,
            "http://127.0.0.1:8787/v1/media/sound/preview?signature=x"
        )
        .is_ok());
        let mut settings=state.library.settings().unwrap();
        settings.supabase_url="https://test.supabase.co".into();
        state.library.save_settings(&settings).unwrap();
        assert!(media_url(&state,"https://test.supabase.co/storage/v1/object/sign/samplevault-previews/id/preview.wav?token=x").is_ok());
        for bad in [
            "https://test.supabase.co/storage/v1/object/sign/other-bucket/file.wav",
            "https://evil.supabase.co/storage/v1/object/sign/samplevault-previews/file.wav",
            "https://evil.invalid/v1/media/sound/preview",
            "http://user:pass@127.0.0.1:8787/v1/media/sound/preview",
            "http://127.0.0.1:8787/private",
        ] {
            assert!(media_url(&state, bad).is_err());
        }
    }
    async fn preview_fixture(bytes: Vec<u8>) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 4096];
            let n = socket.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).contains("/preview"));
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        bytes.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
            socket.write_all(&bytes).await.unwrap();
        });
        (port, server)
    }
    #[tokio::test]
    async fn listening_to_preview_never_prepares_or_queues_the_original() {
        let t = tempfile::tempdir().unwrap();
        let source = t.path().join("short-preview.wav");
        audio::write_wav(
            &source,
            &audio::Audio {
                samples: vec![0.1; 16000],
                sample_rate: 16000,
                channels: 1,
            },
        )
        .unwrap();
        let bytes = std::fs::read(source).unwrap();
        let (port, server) = preview_fixture(bytes).await;
        let state = state(&t, port);
        let catalog = r9_cloud_library::cloud::Catalog::new(state.library.clone()).unwrap();
        catalog.add_root("root_main", "Cloud", true, false).unwrap();
        let root = catalog.roots().unwrap().remove(0);
        catalog
            .upsert(
                &root,
                &r9_cloud_library::cloud::DriveFile {
                    id: "file_audio".into(),
                    name: "kick_136.wav".into(),
                    parents: vec![root.id.clone()],
                    size: "2000000".into(),
                    version: "1".into(),
                    mime_type: "audio/wav".into(),
                    ..Default::default()
                },
                "x",
            )
            .unwrap();
        let id = state
            .library
            .search(&r9_cloud_library::SearchQuery::default())
            .unwrap()
            .samples[0]
            .id
            .clone();
        let path = receive_preview(
            &state,
            &id,
            &format!("http://127.0.0.1:{port}/v1/media/{id}/preview"),
        )
        .await
        .unwrap();
        assert_eq!(audio::decode(&path).unwrap().duration(), 1.);
        assert!(path.starts_with(state.library.cache_dir()));
        assert!(state.library.resolve_audio(&id).is_err());
        assert_eq!(state.library.stats().unwrap().vault_bytes, 0);
        let queued: i64 = state
            .library
            .connect()
            .unwrap()
            .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(queued, 0);
        assert!(
            !state
                .library
                .search(&r9_cloud_library::SearchQuery::default())
                .unwrap()
                .samples[0]
                .ready
        );
        server.await.unwrap();
    }
    #[tokio::test]
    async fn damaged_preview_does_not_accumulate_partial_files_or_mark_a_sound_ready() {
        let t = tempfile::tempdir().unwrap();
        let (port, server) = preview_fixture(b"damaged audio".to_vec()).await;
        let state = state(&t, port);
        let id = "a".repeat(64);
        assert!(receive_preview(
            &state,
            &id,
            &format!("http://127.0.0.1:{port}/v1/media/{id}/preview")
        )
        .await
        .is_err());
        assert_eq!(
            std::fs::read_dir(state.library.cache_dir())
                .unwrap()
                .count(),
            0
        );
        assert_eq!(state.library.stats().unwrap().vault_bytes, 0);
        server.await.unwrap();
    }
    #[tokio::test]
    async fn public_catalog_sync_does_not_consult_session_or_send_credentials(){
        use std::io::Write;
        let t=tempfile::tempdir().unwrap();let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
        let state=state(&t,listener.local_addr().unwrap().port());
        let server=tokio::spawn(async move {
            // An older server without the snapshot: the change feed is read instead.
            let (mut socket,_)=listener.accept().await.unwrap();let mut bytes=vec![0;8192];let n=socket.read(&mut bytes).await.unwrap();
            let request=String::from_utf8_lossy(&bytes[..n]);assert!(request.starts_with("GET /v1/catalog/snapshot?after="));assert!(!request.to_ascii_lowercase().contains("authorization:"));
            socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();drop(socket);
            let (mut socket,_)=listener.accept().await.unwrap();let mut bytes=vec![0;8192];let n=socket.read(&mut bytes).await.unwrap();
            let request=String::from_utf8_lossy(&bytes[..n]);assert!(request.starts_with("GET /v1/catalog/changes?cursor="));assert!(!request.to_ascii_lowercase().contains("authorization:"));
            assert!(request.to_ascii_lowercase().contains("accept-encoding: gzip"));
            let mut encoder=flate2::write::GzEncoder::new(Vec::new(),flate2::Compression::fast());
            encoder.write_all(br#"{"cursor":"00000000000000000001","events":[],"hasMore":false}"#).unwrap();
            let body=encoder.finish().unwrap();
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        });
        let result=remote::FORBID_AUTH_LOOKUP.scope(true,sync_catalog(&state, None, false)).await.unwrap();
        assert_eq!(result["changed"],0);assert_eq!(state.library.get_value("remote_catalog_cursor").unwrap().as_deref(),Some("00000000000000000001"));
        server.await.unwrap();
    }

    /// Answers by path until dropped; every request line is kept.
    async fn site(answer: impl Fn(&str) -> (u16, Vec<u8>, &'static str) + Send + 'static) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let log = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut bytes = vec![0; 8192];
                let n = socket.read(&mut bytes).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&bytes[..n]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                log.lock().unwrap().push(path.clone());
                let (status, body, headers) = answer(&path);
                let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n", body.len()).as_bytes()).await;
                let _ = socket.write_all(&body).await;
            }
        });
        (port, asked)
    }

    #[tokio::test]
    async fn a_first_sync_that_was_cut_off_goes_on_where_it_stopped() {
        use std::sync::atomic::{AtomicBool, Ordering};
        fn id(c: char) -> String {
            c.to_string().repeat(64)
        }
        let sound = |c: char, at: i64| json!({"id":id(c),"name":format!("Kick {c}"),"filename":"k.wav","packName":"P","packId":"p","duration":1.0,"analysisState":"ready","createdAt":at});
        let wave = |c: char| json!({"id":id(c),"waveformDuration":2.0,"duration":2.0,"waveformV3":{"peaks":"AAAA","frames":88200,"rate":44100,"lanes":1,"version":"v"}});
        let broken = std::sync::Arc::new(AtomicBool::new(true));
        let down = broken.clone();
        let (first, second) = (id('a'), id('b'));
        let (port, asked) = site(move |path| {
            let page = |v: Value| (200, v.to_string().into_bytes(), "Content-Type: application/json\r\n");
            if path.contains("fields=waveforms") {
                return if path.ends_with("after=") { page(json!({"after":first,"hasMore":true,"waveforms":[wave('a')]})) }
                    else { page(json!({"after":second,"hasMore":false,"waveforms":[wave('b')]})) };
            }
            if path.starts_with("/v1/catalog/snapshot?after=&") {
                return page(json!({"cursor":"10","total":2,"after":first,"hasMore":true,"samples":[sound('a',1_000)]}));
            }
            if path.starts_with("/v1/catalog/snapshot") {
                return if down.load(Ordering::SeqCst) { (400, b"{}".to_vec(), "") }
                    else { page(json!({"cursor":"99","total":2,"after":second,"hasMore":false,"samples":[sound('b',2_000)]})) };
            }
            (404, vec![], "")
        }).await;
        let t = tempfile::tempdir().unwrap();
        let state = state(&t, port);
        assert!(remote::FORBID_AUTH_LOOKUP.scope(true, sync_catalog(&state, None, false)).await.is_err());
        // What arrived is there, and the library does not count as complete.
        assert_eq!(state.library.cloud_sample_count().unwrap(), 1);
        assert_eq!(state.library.get_value(CURSOR_KEY).unwrap(), None);
        state.library.favorite(&id('a')).unwrap();
        broken.store(false, Ordering::SeqCst);
        let result = remote::FORBID_AUTH_LOOKUP.scope(true, sync_catalog(&state, None, false)).await.unwrap();
        assert_eq!((result["added"].as_u64(), result["packs"].clone()), (Some(1), json!([])));
        assert_eq!(asked.lock().unwrap().iter().filter(|p| p.contains("after=&")).count(), 1, "the first page is not read twice");
        // Changes are followed from before the first page, not from the last one.
        assert_eq!(state.library.get_value(CURSOR_KEY).unwrap().as_deref(), Some("10"));
        assert_eq!(state.library.get_value(SNAPSHOT_KEY).unwrap(), None);
        // The newest sound of the catalog is first, whatever order it came in.
        let recent = state.library.search(&Default::default()).unwrap().samples;
        assert_eq!(recent.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Kick b", "Kick a"]);
        assert!(recent[1].waveform_v3.is_none());

        complete_library(None, state.clone()).await;
        for c in ['a', 'b'] {
            let sample = state.library.record(&id(c)).unwrap().sample;
            assert_eq!(sample.waveform_v3.unwrap().frames, 88200);
            assert_eq!(sample.duration, 2.0);
            assert_eq!(sample.favorite, c == 'a');
        }
        assert_eq!(state.library.get_value(WAVEFORMS_KEY).unwrap(), None);
        // Nothing is left to do, so nothing is asked again.
        let before = asked.lock().unwrap().len();
        complete_library(None, state.clone()).await;
        assert_eq!(asked.lock().unwrap().len(), before);
        // Reading everything again keeps the waveforms that are here.
        sync_catalog(&state, None, true).await.unwrap();
        assert!(state.library.record(&id('a')).unwrap().sample.waveform_v3.is_some());
    }

    #[tokio::test]
    async fn pack_covers_are_kept_without_signing_in() {
        let (id, cover) = ("a".repeat(64), "c".repeat(64));
        let picture = b"webp".to_vec();
        let tag: &'static str = Box::leak(format!("Content-Type: image/webp\r\nETag: \"{}\"\r\n", hex::encode(Sha256::digest(&picture))).into_boxed_str());
        let list = json!({"cursor":"1","after":id,"hasMore":false,"samples":[{"id":id,"name":"S","packName":"P","packId":"p","coverAssetId":cover}]}).to_string();
        let image = format!("/v1/covers/{cover}/image");
        let (port, asked) = site(move |path| {
            if path == image { return (200, picture.clone(), tag); }
            if path.contains("fields=waveforms") { return (200, br#"{"after":"","hasMore":false,"waveforms":[]}"#.to_vec(), ""); }
            if path.starts_with("/v1/catalog/snapshot") { return (200, list.clone().into_bytes(), ""); }
            (404, vec![], "")
        }).await;
        let t = tempfile::tempdir().unwrap();
        let state = state(&t, port);
        remote::FORBID_AUTH_LOOKUP.scope(true, async {
            sync_catalog(&state, None, false).await.unwrap();
            complete_library(None, state.clone()).await;
        }).await;
        assert_eq!(std::fs::read(state.library.artwork_dir().join("covers").join(format!("{cover}.webp"))).unwrap(), b"webp");
        assert_eq!(crate::presets::keep_covers(&state).await.unwrap(), 0, "kept once");
        assert_eq!(asked.lock().unwrap().iter().filter(|p| p.ends_with("/image")).count(), 1);
    }

    /// One change-feed page served for each sync, in order. Like a server from
    /// before the snapshot, which is answered with "not found".
    async fn catalog_pages(pages: Vec<String>) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            for body in pages {
                let mut socket = loop {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let mut bytes = vec![0; 8192];
                    let n = socket.read(&mut bytes).await.unwrap();
                    if !bytes[..n].starts_with(b"GET /v1/catalog/snapshot") {
                        break socket;
                    }
                    socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
                };
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
                socket.write_all(body.as_bytes()).await.unwrap();
            }
        });
        (port, server)
    }

    #[tokio::test]
    async fn each_new_pack_is_told_once() {
        let sample = |id: char, pack: &str| json!({"action":"upsert","sample":{"id":id.to_string().repeat(64),"name":"S","filename":"s.wav","packName":pack,"packId":format!("id-{pack}"),"coverAssetId":"c".repeat(64)}});
        let first = json!({"cursor":"00000000000000000001","hasMore":false,"events":[sample('a',"Old Pack")]}).to_string();
        let second = json!({"cursor":"00000000000000000004","hasMore":false,"events":[sample('b',"Fresh Pack"),sample('c',"Fresh Pack"),sample('d',"Old Pack")]}).to_string();
        // The rest of the same upload arrives in a later batch.
        let third = json!({"cursor":"00000000000000000006","hasMore":false,"events":[sample('e',"Fresh Pack"),sample('f',"Fresh Pack")]}).to_string();
        let t = tempfile::tempdir().unwrap();
        let (port, server) = catalog_pages(vec![first, second, third]).await;
        let state = state(&t, port);
        let connected = remote::FORBID_AUTH_LOOKUP.scope(true, sync_catalog(&state, None, false)).await.unwrap();
        assert_eq!(connected["packs"], json!([])); // the first sync is the library connecting, not news
        let result = remote::FORBID_AUTH_LOOKUP.scope(true, sync_catalog(&state, None, false)).await.unwrap();
        // Only the new pack is news; a sound added to a pack the user has is not.
        assert_eq!(
            result["packs"],
            json!([{"pack":"Fresh Pack","packId":"id-Fresh Pack","count":2,"newPack":true,"coverAssetId":"c".repeat(64)}])
        );
        assert_eq!(result["notified"], true);
        let catalog = r9_cloud_library::cloud::Catalog::new(state.library.clone()).unwrap();
        catalog.notifications(true).unwrap(); // the user opens the bell
        let later = remote::FORBID_AUTH_LOOKUP.scope(true, sync_catalog(&state, None, false)).await.unwrap();
        server.await.unwrap();
        assert_eq!(later["packs"], json!([]), "the same pack is not announced again");
        assert_eq!(later["notified"], false, "the bell stays quiet");
        let told = catalog.notifications(false).unwrap();
        let told: Vec<(String, String, String, bool)> = told.as_array().unwrap().iter()
            .map(|n| (n["title"].as_str().unwrap().into(), n["pack"].as_str().unwrap().into(), n["body"].as_str().unwrap().into(), n["read"] == true))
            .collect();
        assert_eq!(told.iter().filter(|n| n.1 == "Fresh Pack").count(), 1, "{told:?}");
        assert!(told.contains(&("New pack arrived".into(), "Fresh Pack".into(), "4 sounds".into(), true)), "{told:?}");
        assert!(!told.iter().any(|n| n.1 == "Old Pack"), "{told:?}");
        assert!(told.contains(&("Library connected".into(), "".into(), "1 sounds added to your library".into(), true)), "{told:?}");
    }

    #[tokio::test]
    async fn an_incomplete_library_is_read_again_and_keeps_favorites() {
        let upsert = |id: char| json!({"action":"upsert","sample":{"id":id.to_string().repeat(64),"name":"S","filename":"s.wav","packName":"P","packId":"p"}});
        let page = |cursor: &str, total: u64, events: Vec<Value>| json!({"cursor":cursor,"hasMore":false,"total":total,"events":events}).to_string();
        let t = tempfile::tempdir().unwrap();
        let (port, server) = catalog_pages(vec![
            page("1", 2, vec![upsert('a'), upsert('b')]),
            // Nothing new, but the server has three sounds and this library two.
            page("1", 3, vec![]),
            // Everything again: `b` is gone, `c` and `d` were missed, one entry is unreadable.
            page("4", 3, vec![upsert('a'), json!({"action":"upsert","sample":{"id":"../x"}}), upsert('c'), upsert('d')]),
            page("4", 3, vec![]),
            // The server still claims more than it sends: not repaired forever.
            page("4", 9, vec![]),
            page("4", 9, vec![upsert('a'), upsert('c'), upsert('d')]),
            page("4", 9, vec![]),
        ]).await;
        let state = state(&t, port);
        let id = |c: char| c.to_string().repeat(64);
        sync_catalog(&state, None, false).await.unwrap();
        state.library.favorite(&id('a')).unwrap();
        let repaired = sync_catalog(&state, None, false).await.unwrap();
        assert_eq!((repaired["added"].as_u64(), repaired["packs"].clone()), (Some(2), json!([])));
        assert_eq!(state.library.cloud_sample_count().unwrap(), 3);
        assert!(state.library.record(&id('a')).unwrap().sample.favorite);
        assert_eq!(state.library.record(&id('b')).unwrap().sample.cloud_state, "removed");
        for _ in 0..3 {
            sync_catalog(&state, None, false).await.unwrap();
        }
        server.await.unwrap();
    }

    #[tokio::test]
    async fn an_install_from_before_the_data_version_reads_everything_once() {
        let page = |events: Value| json!({"cursor":"7","hasMore":false,"events":events}).to_string();
        let id = "a".repeat(64);
        let t = tempfile::tempdir().unwrap();
        let (port, server) = catalog_pages(vec![
            page(json!([{"action":"upsert","sample":{"id":id,"name":"S","packName":"P","packId":"p"}}])),
            page(json!([])),
        ]).await;
        let state = state(&t, port);
        state.library.set_value(CURSOR_KEY, "7").unwrap();
        assert_eq!(sync_catalog(&state, None, false).await.unwrap()["added"], 1);
        assert_eq!(sync_catalog(&state, None, false).await.unwrap()["changed"], 0);
        assert_eq!(state.library.get_value(FULL_CURSOR_KEY).unwrap(), None);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn catalog_sync_persists_pack_genre_for_desktop_filters() {
        let id = "a".repeat(64);
        let page = json!({"cursor":"00000000000000000001","hasMore":false,"events":[
            {"action":"upsert","sample":{"id":id,"name":"Hip Hop Kick","genre":"Melodic Bass","packGenre":"Melodic Bass","packId":"test","packName":"Test Pack"}}
        ]}).to_string();
        let t = tempfile::tempdir().unwrap();
        let (port, server) = catalog_pages(vec![page]).await;
        let state = state(&t, port);
        sync_catalog(&state, None, false).await.unwrap();
        server.await.unwrap();
        assert_eq!(state.library.record(&id).unwrap().sample.pack_genre, "Melodic Bass");
        let filter = r9_cloud_library::SearchQuery { genre: Some("Melodic Bass".into()), ..Default::default() };
        assert_eq!(state.library.search(&filter).unwrap().total, 1);
    }
}
