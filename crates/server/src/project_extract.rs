//! Worker for the Project Library (Phase 1).
//!
//! Processes `project-extract` jobs: downloads a project's uploaded ZIP from
//! object storage, inventories it with the hardened `archive` scanner, extracts
//! its audio members, and for each sample derives a V4 waveform (shared cache)
//! and uploads a playable copy with its own tempo and key. The `.flp` gives the
//! project's tempo, FL version, the plugins it loads (instruments and mixer
//! effects, VSTs named from their state) and a key estimated from its notes.
//! Everything untrusted goes through the existing zip-slip / symlink / zip-bomb
//! / ratio / entry-count protections in `crates/library`.

use crate::{routes::now, storage, AppState};
use anyhow::{ensure, Context, Result};
use r9_cloud_library::sound_types::{classify, SoundInfo};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Tighter caps than the catalog's Drive importer: project ZIPs are uploaded by
/// staff but still treated as untrusted input.
// Projects can be any upload size; these are decompression-safety ceilings, not
// an upload limit — generous, but still bounded so a hostile or runaway archive
// cannot exhaust the worker's disk. Per-entry ratio/zip-bomb guards live in the
// archive scanner and stay in force.
const MAX_AUDIO_TOTAL: u64 = 64 * 1024 * 1024 * 1024; // 64 GiB of extracted audio per project.
const MAX_INVENTORY_EXPANDED: u64 = 128 * 1024 * 1024 * 1024; // declared-size ceiling for the scan.
const MAX_PREVIEW_BYTES: usize = 96 * 1024 * 1024; // only upload reasonably sized samples for playback.

pub fn start(s: AppState) {
    tokio::spawn(async move {
        if let Err(error) = run(s).await {
            tracing::error!(%error, "Project extract worker stopped");
        }
    });
}

pub async fn run(s: AppState) -> Result<()> {
    // Plugin pictures for the dependencies this worker records.
    crate::plugin_icons::start(s.clone());
    crate::reanalysis::report("projects", crate::reanalysis::projects(&s).await);
    loop {
        match work_one(&s).await {
            Ok(true) => continue,
            Ok(false) => tokio::time::sleep(Duration::from_secs(5)).await,
            Err(error) => {
                tracing::warn!(%error, "Project extract loop error");
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    }
}

async fn work_one(s: &AppState) -> Result<bool> {
    let row = sqlx::query(
        "SELECT id,attempts,payload FROM source_jobs \
         WHERE kind='project-extract' AND state IN ('queued','retry') AND next_attempt<=$1 \
         ORDER BY next_attempt,id LIMIT 1",
    )
    .bind(now())
    .fetch_optional(&s.db)
    .await?;
    let Some(row) = row else { return Ok(false) };
    let job: String = row.get("id");
    let attempts: i64 = row.get("attempts");
    let payload: String = row.get("payload");
    let project = serde_json::from_str::<Value>(&payload)
        .ok()
        .and_then(|v| v["projectId"].as_str().map(str::to_owned))
        .context("project-extract payload missing projectId")?;

    let claimed = sqlx::query("UPDATE source_jobs SET state='running' WHERE id=$1 AND state IN ('queued','retry')")
        .bind(&job)
        .execute(&s.db)
        .await?
        .rows_affected();
    if claimed == 0 {
        return Ok(false);
    }

    match extract(s, &project).await {
        Ok(()) => {
            sqlx::query("UPDATE source_jobs SET state='complete',error='' WHERE id=$1")
                .bind(&job)
                .execute(&s.db)
                .await?;
        }
        Err(error) => {
            let message = format!("{error:#}");
            let state = if attempts >= 5 { "failed" } else { "retry" };
            sqlx::query("UPDATE source_jobs SET state=$1,attempts=$2,next_attempt=$3,error=$4 WHERE id=$5")
                .bind(state)
                .bind(attempts + 1)
                .bind(now() + (30_000_i64 << attempts.min(6)))
                .bind(&message)
                .bind(&job)
                .execute(&s.db)
                .await?;
            if state == "failed" {
                sqlx::query("UPDATE projects SET status='failed',error=$2,updated_at=$3 WHERE id=$1")
                    .bind(&project)
                    .bind(&message)
                    .bind(now())
                    .execute(&s.db)
                    .await?;
                let _ = crate::admin::audit_now(s, "system", "project.failed", &project, json!({"status": "failed"}), "Project processing failed").await;
            }
            tracing::warn!(%error, project, "Project extract deferred");
        }
    }
    Ok(true)
}

async fn extract(s: &AppState, project: &str) -> Result<()> {
    let source_key: String = sqlx::query_scalar("SELECT source_object_key FROM projects WHERE id=$1")
        .bind(project)
        .fetch_optional(&s.db)
        .await?
        .context("project row vanished")?;

    // Isolated scratch directory per project; always cleaned up.
    let work = std::env::temp_dir().join(format!("r9-project-{project}"));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    let result = extract_inner(s, project, &source_key, &work).await;
    let _ = std::fs::remove_dir_all(&work);
    result
}

async fn extract_inner(s: &AppState, project: &str, source_key: &str, work: &Path) -> Result<()> {
    // 1. Download the ZIP from object storage to the scratch directory.
    let zip_path = work.join("source.zip");
    download(s, source_key, &zip_path).await.context("downloading project ZIP")?;
    let zip_size = std::fs::metadata(&zip_path)?.len();

    // 2. Inventory every member with the hardened scanner (central-directory only).
    let items = {
        let file = std::fs::File::open(&zip_path)?;
        r9_cloud_library::archive::inspect(file, zip_size, MAX_INVENTORY_EXPANDED)
            .context("scanning project ZIP")?
    };

    // 3. Extract audio members (zip-slip / symlink / ratio / size protected).
    let audio_dir = work.join("audio");
    let audio_paths = r9_cloud_library::archive::extract_audio(&zip_path, &audio_dir, MAX_AUDIO_TOTAL)
        .context("extracting project audio")?;
    let audio_root = audio_dir.canonicalize().unwrap_or(audio_dir.clone());

    // 3b. Extract the project file(s) and candidate cover images (non-audio).
    let aux_dir = work.join("aux");
    let flp_paths = r9_cloud_library::archive::extract_members(&zip_path, &aux_dir, 64 * 1024 * 1024, 8, |p| p.to_ascii_lowercase().ends_with(".flp"))
        .unwrap_or_default();
    let image_paths = r9_cloud_library::archive::extract_members(&zip_path, &aux_dir, 48 * 1024 * 1024, 16, is_image_path)
        .unwrap_or_default();

    // Read tempo, key, FL version and plugins out of the project file. A ZIP can
    // carry autosaves next to the project, so the largest .flp is taken as the
    // project, preferring one that parsed cleanly.
    let mut flp_candidates: Vec<(u64, &std::path::PathBuf)> =
        flp_paths.iter().map(|p| (std::fs::metadata(p).map(|m| m.len()).unwrap_or(0), p)).collect();
    flp_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let mut flp: Option<r9_cloud_library::flp::FlpInfo> = None;
    for (_, path) in flp_candidates {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let Ok(info) = r9_cloud_library::flp::analyze(&bytes) else { continue };
        let better = flp.as_ref().is_none_or(|have| !have.reliable && info.reliable);
        if better {
            flp = Some(info);
        }
        if flp.as_ref().is_some_and(|i| i.reliable) {
            break;
        }
    }
    let flp = flp.unwrap_or_default();

    // Reprocessing: clear prior derived rows for this project first (idempotent).
    sqlx::query("DELETE FROM project_sample_waveforms WHERE project_asset_id IN (SELECT id FROM project_assets WHERE project_id=$1)")
        .bind(project).execute(&s.db).await?;
    sqlx::query("DELETE FROM project_assets WHERE project_id=$1").bind(project).execute(&s.db).await?;
    sqlx::query("DELETE FROM project_plugins WHERE project_id=$1").bind(project).execute(&s.db).await?;

    let mut sample_count = 0_i64;
    let mut asset_count = 0_i64;
    // key -> (display, kind, source, uses). kind: instrument | effect;
    // source: vst | native (read from the .flp) | preset (from preset files).
    let mut plugins: std::collections::BTreeMap<String, (String, String, String, i64)> = std::collections::BTreeMap::new();

    // 4. Samples: upload a playable copy + derive a waveform + classify.
    for path in &audio_paths {
        let rel = path.strip_prefix(&audio_root).unwrap_or(path);
        let entry_path = rel.to_string_lossy().replace('\\', "/");
        let (folder, filename) = split_path(&entry_path);
        let ext = extension(&filename);
        let bytes = std::fs::read(path)?;
        let byte_size = bytes.len() as i64;
        let sha = hex::encode(Sha256::digest(&bytes));
        let asset_id = uuid::Uuid::new_v4().to_string();

        // Playable preview copy (best effort; never fails the whole job).
        let preview_key = format!("projects/{project}/samples/{sha}.{ext}");
        let (stored_key, preview_state) = match put_object(s, &preview_key, bytes, content_type(&ext)).await {
            Ok(()) => (preview_key, "ready"),
            Err(error) => {
                tracing::warn!(%error, %entry_path, "Project sample preview upload failed");
                (String::new(), "unavailable")
            }
        };

        // V4 waveform in the shared content-addressed cache.
        let content_key = format!("project-wave-v4:{sha}");
        let mut duration: Option<f64> = None;
        let mut has_waveform = false;
        match crate::waveforms::measure_and_store_file(s, &content_key, path, &ext).await {
            Ok(secs) => {
                duration = Some(secs);
                has_waveform = true;
            }
            Err(error) => tracing::warn!(%error, %entry_path, "Project sample waveform failed"),
        }

        let sound = classify(&SoundInfo { name: &filename, folder_path: &folder, ..Default::default() });
        let sound_types = json!(sound.types).to_string();
        let genres = json!(sound.genres).to_string();
        let instrument = sound.instrument.unwrap_or_default();

        // Tempo and key of the sample itself (loops have both; one-shots
        // usually neither). Best effort, off the async runtime.
        let (sample_bpm, sample_key) = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || {
                r9_cloud_library::audio::decode(&path)
                    .map(|audio| {
                        let analysis = r9_cloud_library::audio::analyze(&audio);
                        (analysis.bpm, analysis.key)
                    })
                    .unwrap_or((None, None))
            })
            .await
            .unwrap_or((None, None))
        };

        sqlx::query(
            "INSERT INTO project_assets(id,project_id,kind,entry_path,filename,folder_path,byte_size,content_sha256,instrument,sound_types,genres,duration,preview_object_key,preview_state,created_at,bpm,audio_key) \
             VALUES($1,$2,'sample',$3,$4,$5,$6,$7,$8,$9,$10,CAST($11 AS DOUBLE PRECISION),$12,$13,$14,CAST($15 AS DOUBLE PRECISION),$16)",
        )
        .bind(&asset_id).bind(project).bind(&entry_path).bind(&filename).bind(&folder)
        .bind(byte_size).bind(&sha).bind(&instrument).bind(&sound_types).bind(&genres)
        .bind(crate::storage::optional_real(duration)).bind(&stored_key).bind(preview_state).bind(now())
        .bind(crate::storage::optional_real(sample_bpm)).bind(sample_key)
        .execute(&s.db).await?;

        if has_waveform {
            sqlx::query("INSERT INTO project_sample_waveforms(project_asset_id,content_key) VALUES($1,$2) ON CONFLICT(project_asset_id) DO UPDATE SET content_key=excluded.content_key")
                .bind(&asset_id).bind(&content_key).execute(&s.db).await?;
        }
        sample_count += 1;
        asset_count += 1;
    }

    // 5. Non-audio members: record assets + collect plugin dependencies.
    for item in &items {
        if item.directory || item.status == "skipped" || item.kind == "audio" {
            continue;
        }
        if r9_cloud_library::archive::ignored_member(&item.path) {
            continue;
        }
        let (folder, filename) = split_path(&item.path);
        let ext = extension(&filename);
        let plugin = plugin_of(&ext);
        let kind = match ext.as_str() {
            "flp" => "flp",
            "mid" | "midi" => "midi",
            _ if is_preset(&ext) => "preset",
            "jpg" | "jpeg" | "png" | "webp" | "gif" => "image",
            _ => "other",
        };
        let plugin_key = plugin.map(|p| p.0).unwrap_or("");
        sqlx::query(
            "INSERT INTO project_assets(id,project_id,kind,entry_path,filename,folder_path,byte_size,plugin_key,created_at) \
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
        )
        .bind(uuid::Uuid::new_v4().to_string()).bind(project).bind(kind)
        .bind(&item.path).bind(&filename).bind(&folder).bind(item.bytes as i64)
        .bind(plugin_key).bind(now())
        .execute(&s.db).await?;
        asset_count += 1;

        if let Some((key, display)) = plugin {
            // Presets for a synth imply the synth; uses = preset files for it.
            let entry = plugins
                .entry(key.to_string())
                .or_insert_with(|| (display.to_string(), "instrument".to_string(), "preset".to_string(), 0));
            entry.3 += 1;
        }
    }

    // 5b. Plugins the project file loads (VST/AU and FL's own). These are what
    // the project needs; they win over the preset-derived guess for the same key.
    for p in &flp.plugins {
        let key = plugin_slug(&p.name);
        if key.is_empty() {
            continue;
        }
        let source = if p.native { "native" } else { "vst" };
        plugins.insert(key, (p.name.clone(), p.kind.as_str().to_string(), source.to_string(), i64::from(p.instances)));
    }

    // 6. Persist plugin dependencies + queue their icons for resolution.
    for (key, (display, pkind, source, shown)) in &plugins {
        sqlx::query(
            "INSERT INTO project_plugins(project_id,plugin_key,display_name,kind,source,asset_count) \
             VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(project_id,plugin_key) DO UPDATE SET display_name=excluded.display_name,kind=excluded.kind,source=excluded.source,asset_count=excluded.asset_count",
        )
        .bind(project).bind(key).bind(display).bind(pkind).bind(source).bind(*shown)
        .execute(&s.db).await?;
        sqlx::query(
            "INSERT INTO plugin_icons(plugin_key,display_name,state,created_at,updated_at) \
             VALUES($1,$2,'pending',$3,$3) ON CONFLICT(plugin_key) DO UPDATE SET display_name=excluded.display_name",
        )
        .bind(key).bind(display).bind(now())
        .execute(&s.db).await?;
    }

    // 6b. Cover: upload the largest candidate image (best effort).
    let mut cover_key = String::new();
    if let Some(path) = image_paths.iter().max_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)) {
        if let Ok(bytes) = std::fs::read(path) {
            let ext = extension(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            let key = format!("projects/{project}/cover.{ext}");
            match put_object(s, &key, bytes, image_content_type(&ext)).await {
                Ok(()) => cover_key = key,
                Err(error) => tracing::warn!(%error, "Project cover upload failed"),
            }
        }
    }

    // 7. Mark ready + publish counts; emit a realtime admin event.
    sqlx::query("UPDATE projects SET status='ready',error='',daw='fl-studio',bpm=CAST($2 AS DOUBLE PRECISION),cover_object_key=$3,asset_count=$4,sample_count=$5,plugin_count=$6,updated_at=$7,audio_key=$8,daw_version=$9 WHERE id=$1")
        .bind(project)
        .bind(crate::storage::optional_real(flp.bpm))
        .bind(&cover_key)
        .bind(asset_count).bind(sample_count).bind(plugins.len() as i64).bind(now())
        .bind(flp.key.as_deref())
        .bind(flp.fl_version.as_str())
        .execute(&s.db).await?;
    let _ = crate::admin::audit_now(s, "system", "project.ready", project, json!({"status": "ready", "assetCount": asset_count, "sampleCount": sample_count, "pluginCount": plugins.len()}), "Project processing complete").await;
    Ok(())
}

async fn download(s: &AppState, key: &str, dest: &Path) -> Result<()> {
    // Project sources live in Google Drive (`drive:<fileId>`); legacy sources are
    // R2 objects reached with a presigned GET.
    if let Some(file_id) = crate::drive_storage::file_id(key) {
        return crate::drive_storage::download_to(s, file_id, dest).await;
    }
    let url = storage::presign_project(&s.config, "GET", key, 900).map_err(|e| anyhow::anyhow!("presign GET: {e:?}"))?;
    let mut resp = s.http.get(url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(dest).await?;
    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

async fn put_object(s: &AppState, key: &str, bytes: Vec<u8>, content_type: &str) -> Result<()> {
    ensure!(bytes.len() <= MAX_PREVIEW_BYTES, "sample too large for preview");
    let url = storage::presign_project(&s.config, "PUT", key, 900).map_err(|e| anyhow::anyhow!("presign PUT: {e:?}"))?;
    let resp = s
        .http
        .put(url)
        .header("content-type", content_type)
        .body(bytes)
        .send()
        .await?;
    ensure!(resp.status().is_success(), "object storage rejected the upload ({})", resp.status());
    Ok(())
}

fn split_path(entry: &str) -> (String, String) {
    match entry.rsplit_once('/') {
        Some((folder, filename)) => (folder.to_string(), filename.to_string()),
        None => (String::new(), entry.to_string()),
    }
}

fn extension(filename: &str) -> String {
    Path::new(filename)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn is_image_path(path: &str) -> bool {
    let ext = extension(path);
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif")
}

fn image_content_type(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => "application/octet-stream",
    }
}

/// A stable key for a plugin named by a project file: lowercased, non-alphanumerics folded to dashes.
fn plugin_slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').chars().take(48).collect()
}

fn content_type(ext: &str) -> &'static str {
    match ext {
        "wav" | "wave" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "m4a" | "aac" => "audio/mp4",
        _ => "application/octet-stream",
    }
}

/// Map a preset/instrument file extension to the plugin it belongs to.
/// `(plugin_key, display_name, kind)`.
/// A preset or patch file (recorded as a "preset" asset).
fn is_preset(ext: &str) -> bool {
    matches!(ext, "fst" | "serumpreset" | "vital" | "nmsv" | "nmsvx" | "fxp" | "fxb" | "vstpreset" | "sf2" | "sfz" | "h2p")
}

/// The synth a preset file belongs to, when its format names one. Generic
/// formats (FL .fst, VST .fxp/.vstpreset, SoundFonts) say nothing about which
/// plugin the project needs, so they imply none.
fn plugin_of(ext: &str) -> Option<(&'static str, &'static str)> {
    Some(match ext {
        "serumpreset" => ("serum", "Serum"),
        "vital" => ("vital", "Vital"),
        "nmsv" => ("massive", "Massive"),
        "nmsvx" => ("massive-x", "Massive X"),
        "h2p" => ("u-he", "u-he"),
        _ => return None,
    })
}
