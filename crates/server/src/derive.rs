//! `derive-v1` worker: one pass per published sample produces the lossless instant
//! preview (uploaded to the preview CDN bucket), waveform v4 and loudness.
//!
//! Content-addressed: the preview object key is the PCM hash, so re-imports and
//! duplicate files reuse one object. New samples are enqueued at publish time with
//! high priority; a backfill loop covers the existing catalog at low priority.
use crate::{error::ApiResult, AppState};
use anyhow::{ensure, Context, Result};
use axum::{
    extract::{Path, State},
    Json,
};
use serde_json::{json, Value};
use sqlx::Row;
use std::time::Duration;

pub const JOB: &str = "derive-v1";
/// Originals above this size keep using the streaming path.
pub const MAX_ORIGINAL_BYTES: u64 = 256 * 1024 * 1024;
/// Peak memory of one derivation is about this multiple of the original size
/// (original + 32-bit samples for encode and analysis + preview).
const MEMORY_FACTOR: u64 = 8;

/// Global memory budget (MiB) shared by all derive workers, so several large
/// originals can never run at once and exceed the container limit.
fn memory_budget() -> &'static tokio::sync::Semaphore {
    static BUDGET: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    BUDGET.get_or_init(|| {
        let mib = std::env::var("DERIVE_MEMORY_MB").ok().and_then(|v| v.parse().ok()).unwrap_or(1800usize);
        tokio::sync::Semaphore::new(mib.max(64))
    })
}

fn memory_cost_mib(original_bytes: u64) -> u32 {
    ((original_bytes * MEMORY_FACTOR) / 1_048_576 + 16).min(u32::MAX as u64) as u32
}
const NEW_SAMPLE_PRIORITY: i64 = -900_000_000_000;

pub fn job_id(sample: &str, version: &str) -> String {
    format!("{JOB}:{sample}:{version}")
}

/// Queue a derive job (idempotent). Called when samples are published.
pub async fn enqueue<'e, E>(db: E, sample: &str, version: &str, urgent: bool) -> Result<()>
where
    E: sqlx::Executor<'e, Database = sqlx::Any>,
{
    sqlx::query("INSERT INTO source_jobs(id,kind,payload,next_attempt) VALUES($1,$2,$3,$4) ON CONFLICT(id) DO NOTHING")
        .bind(job_id(sample, version))
        .bind(JOB)
        .bind(sample)
        .bind(if urgent { NEW_SAMPLE_PRIORITY } else { crate::routes::now() })
        .execute(db)
        .await?;
    Ok(())
}

fn object_key(hash: &str, extension: &str) -> String {
    format!("previews/v1/{}/{hash}.{extension}", &hash[..2])
}

pub fn public_url(s: &AppState, object_key: &str) -> String {
    format!("{}/{object_key}", s.config.preview_public_url)
}

fn preview_storage(s: &AppState) -> crate::config::Config {
    let mut config = (*s.config).clone();
    config.r2_account_id = s.config.preview_r2_account_id.clone();
    config.r2_bucket = s.config.preview_r2_bucket.clone();
    config.r2_access_key = s.config.preview_r2_access_key.clone();
    config.r2_secret_key = s.config.preview_r2_secret_key.clone();
    config
}

pub(crate) async fn upload(s: &AppState, key: &str, bytes: Vec<u8>, content_type: &str) -> Result<()> {
    let config = preview_storage(s);
    // Content-addressed: an existing object is already correct.
    let head = crate::storage::presign(&config, "HEAD", key, 120).map_err(|e| anyhow::anyhow!("{}", e.2))?;
    if s.http.head(head).timeout(Duration::from_secs(15)).send().await.is_ok_and(|r| r.status().is_success()) {
        return Ok(());
    }
    let put = crate::storage::presign(&config, "PUT", key, 600).map_err(|e| anyhow::anyhow!("{}", e.2))?;
    let response = s
        .http
        .put(put)
        .header("content-type", content_type)
        .header("cache-control", "public, max-age=31536000, immutable")
        .body(bytes)
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .map_err(|e| e.without_url())?;
    ensure!(response.status().is_success(), "Preview upload failed: {}", response.status());
    Ok(())
}

fn content_type(extension: &str) -> &'static str {
    match extension {
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        _ => "application/octet-stream",
    }
}

async fn derive_one(s: &AppState, sample: &str, version: &str, size: u64) -> Result<u64> {
    let budget = memory_budget();
    let cost = memory_cost_mib(size).min(budget_total());
    let _permit = budget.acquire_many(cost).await?;
    let started = std::time::Instant::now();
    tracing::info!(sample, size, cost_mib = cost, "Deriving preview");
    let (original, extension) = s.sources.original_bytes(s, sample).await?;
    let fetched = original.len() as u64;
    tracing::info!(sample, fetched, extension = %extension, "Original fetched");
    let derived = tokio::task::spawn_blocking(move || r9_cloud_library::derive::derive(original, &extension))
        .await?
        .context("Preview derivation failed")?;
    let key = object_key(&derived.content_hash, &derived.extension);
    let codec = serde_json::to_value(derived.codec)?.as_str().unwrap_or("original").to_owned();
    let waveform = serde_json::to_string(&derived.waveform)?;
    let bytes = derived.preview.len() as i64;
    upload(s, &key, derived.preview, content_type(&derived.extension)).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO waveform_v4(content_hash,data) VALUES($1,$2) ON CONFLICT(content_hash) DO NOTHING")
        .bind(&derived.content_hash)
        .bind(&waveform)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM media_previews WHERE sample_id=$1").bind(sample).execute(&mut *tx).await?;
    // The Any driver cannot encode a NULL float for Postgres ("incorrect binary data
    // format"), so an unmeasurable loudness (silence, very short clips) is written as a
    // SQL NULL literal instead of a bound None.
    let lufs = derived.lufs.filter(|v| v.is_finite());
    let lufs_sql = if lufs.is_some() { "$12" } else { "NULL" };
    let peak_slot = if lufs.is_some() { "$13" } else { "$12" };
    let created_slot = if lufs.is_some() { "$14" } else { "$13" };
    let insert = format!("INSERT INTO media_previews(sample_id,version,content_hash,object_key,codec,extension,bytes,rate,channels,bits,frames,lufs,peak,created_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,{lufs_sql},{peak_slot},{created_slot})");
    let query = sqlx::query(&insert)
        .bind(sample)
        .bind(version)
        .bind(&derived.content_hash)
        .bind(&key)
        .bind(&codec)
        .bind(&derived.extension)
        .bind(bytes)
        .bind(i64::from(derived.rate))
        .bind(i64::from(derived.channels))
        .bind(i64::from(derived.bits))
        .bind(derived.frames as i64);
    let query = match lufs {
        Some(value) => query.bind(value),
        None => query,
    };
    query
        .bind(f64::from(derived.peak))
        .bind(crate::routes::now())
        .execute(&mut *tx)
        .await?;
    crate::similar::store(&mut *tx, sample, version, &derived.fingerprint).await?;
    tx.commit().await?;
    tracing::info!(sample, preview_bytes = bytes, ms = started.elapsed().as_millis() as u64, "Preview ready");
    Ok(fetched)
}

/// Diagnostics: `--derive-sample <id>` fetches one original, saves it under
/// `<data>/derive-debug/` and runs the derivation once, printing the result.
pub async fn debug_sample(s: AppState, sample: String) -> Result<()> {
    let (original, extension) = s.sources.original_bytes(&s, &sample).await?;
    let dir = s.config.cloud_data_dir.join("derive-debug");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{sample}.{extension}"));
    std::fs::write(&path, &original)?;
    println!("saved {} ({} bytes)", path.display(), original.len());
    let result = tokio::task::spawn_blocking(move || r9_cloud_library::derive::derive(original, &extension)).await?;
    match result {
        Ok(d) => println!("ok codec={:?} rate={} ch={} bits={} frames={} preview_bytes={}", d.codec, d.rate, d.channels, d.bits, d.frames, d.preview.len()),
        Err(e) => println!("error: {e:#}"),
    }
    Ok(())
}

fn budget_total() -> u32 {
    std::env::var("DERIVE_MEMORY_MB").ok().and_then(|v| v.parse().ok()).unwrap_or(1800u32).max(64)
}

/// Minimum time a worker should spend on `bytes` to stay within `bytes_per_second`.
pub fn budget_delay(bytes: u64, bytes_per_second: f64) -> Duration {
    Duration::from_secs_f64(bytes as f64 / bytes_per_second.max(1.0))
}

/// Longest a single derivation (fetch + decode + encode + upload) may take.
const JOB_TIMEOUT: Duration = Duration::from_secs(180);
/// A job that was running when the worker died this many times is quarantined.
const CRASH_LIMIT: i64 = 3;

/// Called at worker start. Jobs still `running` were interrupted by a crash or
/// restart: count it as an attempt, and quarantine jobs that keep killing the
/// worker so the rest of the queue always makes progress. Returns how many were
/// quarantined.
async fn recover_interrupted(db: &sqlx::AnyPool) -> Result<u64> {
    let quarantined = sqlx::query("UPDATE source_jobs SET state='failed',attempts=attempts+1,
        error='Quarantined: stopped the preview worker repeatedly' WHERE kind=$1 AND state='running' AND attempts+1>=$2")
        .bind(JOB)
        .bind(CRASH_LIMIT)
        .execute(db)
        .await?
        .rows_affected();
    sqlx::query("UPDATE source_jobs SET state='queued',attempts=attempts+1 WHERE kind=$1 AND state='running'")
        .bind(JOB)
        .execute(db)
        .await?;
    Ok(quarantined)
}

/// `error` is NOT NULL (default '') in `source_jobs`.
async fn mark_done(db: &sqlx::AnyPool, job: &str) -> Result<()> {
    sqlx::query("UPDATE source_jobs SET state='done',error='' WHERE id=$1").bind(job).execute(db).await?;
    Ok(())
}

async fn work_one(s: &AppState) -> Result<Option<u64>> {
    let row = sqlx::query("SELECT j.id AS job,j.attempts,j.next_attempt,s.id,s.bytes,a.version FROM source_jobs j
        JOIN samples s ON s.id=j.payload JOIN packs p ON p.id=s.pack_id JOIN asset_registry a ON a.id=s.id
        WHERE j.kind=$1 AND j.state IN ('queued','retry') AND j.next_attempt<=$2
        AND j.id=$1 || ':' || s.id || ':' || a.version AND s.status='published' AND p.status='published'
        ORDER BY j.next_attempt,j.id LIMIT 1")
        .bind(JOB)
        .bind(crate::routes::now())
        .fetch_optional(&s.db)
        .await?;
    let Some(row) = row else { return Ok(None) };
    if row.get::<i64, _>("next_attempt") >= 0 && crate::waveforms::busy_playback(s).await {
        return Ok(None);
    }
    let job = row.get::<String, _>("job");
    let sample = row.get::<String, _>("id");
    let version = row.get::<String, _>("version");
    let claimed = sqlx::query("UPDATE source_jobs SET state='running' WHERE id=$1 AND state IN ('queued','retry')")
        .bind(&job)
        .execute(&s.db)
        .await?
        .rows_affected();
    if claimed == 0 {
        return Ok(None);
    }
    let size = row.try_get::<i64, _>("bytes").unwrap_or(0).max(0) as u64;
    // One file can never stall the queue: a hung fetch or decode becomes a job error.
    let outcome = match tokio::time::timeout(JOB_TIMEOUT, derive_one(s, &sample, &version, size)).await {
        Ok(result) => result,
        Err(_) => Err(anyhow::anyhow!("Timed out after {}s", JOB_TIMEOUT.as_secs())),
    };
    match outcome {
        Ok(bytes) => {
            mark_done(&s.db, &job).await?;
            Ok(Some(bytes))
        }
        Err(error) => {
            let attempts = row.get::<i64, _>("attempts");
            let auth = error.is::<crate::sources::DriveReauthRequired>();
            let state = if !auth && attempts >= 6 { "failed" } else { "retry" };
            // Short, owner-readable reason for the dashboard (no URLs or secrets).
            let reason = if auth {
                "Reconnect Google Drive".to_owned()
            } else {
                // `{:#}` keeps the cause ("…: riff: chunk length exceeds…"), not just the outer context.
                let text = format!("{error:#}");
                format!("Preview could not be prepared: {}", text.chars().take(160).collect::<String>())
            };
            sqlx::query("UPDATE source_jobs SET state=$1,attempts=$2,next_attempt=$3,error=$4 WHERE id=$5")
                .bind(state)
                .bind(attempts + i64::from(!auth))
                .bind(crate::routes::now() + (30_000_i64 << attempts.min(6)))
                .bind(&reason)
                .bind(&job)
                .execute(&s.db)
                .await?;
            tracing::warn!(%error, sample, "Preview derivation deferred");
            Ok(Some(0))
        }
    }
}

const FEATURE_BATCH: usize = 40;

/// Fingerprint samples whose lossless preview already exists (derived before
/// fingerprints were added) straight from the CDN copy: no Google Drive fetch.
async fn backfill_features(s: &AppState) -> Result<u64> {
    let rows = sqlx::query("SELECT m.sample_id,m.version,m.object_key,m.extension FROM media_previews m
        LEFT JOIN sound_features f ON f.sample_id=m.sample_id AND f.version=m.version
        WHERE f.sample_id IS NULL LIMIT 40")
        .fetch_all(&s.db)
        .await?;
    let mut done = 0;
    for row in rows {
        let sample: String = row.get("sample_id");
        let extension: String = row.get("extension");
        // Read from R2 directly with a signed request: Cloudflare answers the
        // public CDN hostname with 403 when called from the origin's own IP.
        let key: String = row.get("object_key");
        let url = crate::storage::presign(&preview_storage(s), "GET", &key, 300).map_err(|e| anyhow::anyhow!("{}", e.2))?;
        let bytes = match s.http.get(&url).timeout(Duration::from_secs(60)).send().await {
            Ok(r) if r.status().is_success() => r.bytes().await?.to_vec(),
            Ok(r) => {
                tracing::warn!(sample, status = %r.status(), "Preview object not readable for fingerprint");
                continue;
            }
            Err(error) => {
                tracing::warn!(sample, error = %error.without_url(), "Preview object fetch failed");
                continue;
            }
        };
        let derived = tokio::task::spawn_blocking(move || r9_cloud_library::derive::derive(bytes, &extension)).await?;
        match derived {
            Ok(d) => {
                crate::similar::store(&s.db, &sample, &row.get::<String, _>("version"), &d.fingerprint).await?;
                done += 1;
            }
            Err(error) => tracing::warn!(%error, sample, "Fingerprint deferred"),
        }
    }
    Ok(done)
}

/// Queue derive jobs for published samples that have no current preview yet.
async fn backfill(s: &AppState) -> Result<u64> {
    let rows = sqlx::query("SELECT s.id,a.version FROM samples s JOIN packs p ON p.id=s.pack_id
        JOIN asset_registry a ON a.id=s.id
        LEFT JOIN media_previews m ON m.sample_id=s.id AND m.version=a.version
        LEFT JOIN source_jobs j ON j.id=$1 || ':' || s.id || ':' || a.version
        WHERE s.status='published' AND p.status='published' AND m.sample_id IS NULL AND j.id IS NULL
        LIMIT 500")
        .bind(JOB)
        .fetch_all(&s.db)
        .await?;
    for row in &rows {
        enqueue(&s.db, &row.get::<String, _>("id"), &row.get::<String, _>("version"), false).await?;
    }
    Ok(rows.len() as u64)
}

pub async fn run(s: AppState) -> Result<()> {
    ensure!(crate::production::enabled(&s), "Derive worker requires a production catalog");
    ensure!(s.config.previews_ready(), "Set PREVIEW_R2_* and PREVIEW_PUBLIC_URL for the derive worker");
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(s.config.cloud_data_dir.join("derive-worker.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    let quarantined = recover_interrupted(&s.db).await?;
    if quarantined > 0 {
        tracing::warn!(quarantined, "Derive jobs that repeatedly crashed the worker were quarantined");
    }
    let concurrency = std::env::var("DERIVE_CONCURRENCY").ok().and_then(|v| v.parse().ok()).unwrap_or(3usize).clamp(1, 8);
    let max_mbps = std::env::var("DERIVE_MAX_MBPS").ok().and_then(|v| v.parse::<f64>().ok()).unwrap_or(20.0).max(0.5);
    // Each worker gets an equal share of the download budget.
    let per_worker = max_mbps * 1_048_576.0 / concurrency as f64;
    let backfill_loop = async {
        loop {
            if crate::connections::connected(&s.config) && !crate::connections::rejected(&s.config)? {
                if let Err(error) = backfill(&s).await {
                    tracing::warn!(%error, "Preview backfill deferred");
                }
                // Keep going while there is a full batch of work (bounded per cycle so
                // new-pack derivation and the preview backfill still get their turn).
                let mut total = 0;
                for _ in 0..30 {
                    match backfill_features(&s).await {
                        Ok(n) => {
                            total += n;
                            if n < FEATURE_BATCH as u64 { break; }
                        }
                        Err(error) => {
                            tracing::warn!(%error, "Fingerprint backfill deferred");
                            break;
                        }
                    }
                }
                if total > 0 {
                    tracing::info!(fingerprinted = total, "Fingerprinted existing previews");
                }
            }
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let workers = futures_util::future::try_join_all((0..concurrency).map(|_| async {
        loop {
            if !crate::connections::connected(&s.config) || crate::connections::rejected(&s.config)? {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
            let started = std::time::Instant::now();
            match work_one(&s).await {
                Ok(Some(bytes)) => {
                    // Keep this worker within its share of DERIVE_MAX_MBPS.
                    let floor = budget_delay(bytes, per_worker);
                    if let Some(rest) = floor.checked_sub(started.elapsed()) {
                        tokio::time::sleep(rest).await;
                    }
                }
                Ok(None) => tokio::time::sleep(Duration::from_millis(500)).await,
                Err(error) => {
                    tracing::warn!(%error, "Derive worker error");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    }));
    tokio::try_join!(backfill_loop, workers)?;
    Ok(())
}

const PREVIEW_COLUMNS: &str = "m.sample_id,m.object_key,m.codec,m.extension,m.bytes,m.rate,m.channels,m.bits,m.frames,m.lufs,m.peak";

fn preview_json(s: &AppState, row: &sqlx::any::AnyRow) -> Value {
    let key: String = row.get("object_key");
    json!({
        "url": public_url(s, &key),
        "codec": row.get::<String,_>("codec"),
        "extension": row.get::<String,_>("extension"),
        "bytes": row.get::<i64,_>("bytes"),
        "rate": row.get::<i64,_>("rate"),
        "channels": row.get::<i64,_>("channels"),
        "bits": row.get::<i64,_>("bits"),
        "frames": row.get::<i64,_>("frames"),
        "lufs": row.try_get::<Option<f64>,_>("lufs").ok().flatten(),
        "peak": row.get::<f64,_>("peak"),
    })
}

/// Preview descriptor for an authorized listener, if the derivative is ready.
pub async fn preview_for(s: &AppState, sample: &str) -> Result<Option<Value>> {
    if s.config.preview_public_url.is_empty() {
        return Ok(None);
    }
    let row = sqlx::query(&format!("SELECT {PREVIEW_COLUMNS}
        FROM media_previews m JOIN asset_registry a ON a.id=m.sample_id AND a.version=m.version WHERE m.sample_id=$1"))
        .bind(sample)
        .fetch_optional(&s.db)
        .await?;
    Ok(row.map(|row| preview_json(s, &row)))
}

/// Previews for many sounds at once: published sounds in a published pack. Sounds without a ready preview are omitted.
pub async fn published_previews(s: &AppState, ids: &[String]) -> Result<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    if s.config.preview_public_url.is_empty() || ids.is_empty() {
        return Ok(out);
    }
    let placeholders: Vec<String> = (0..ids.len()).map(|i| format!("${}", i + 1)).collect();
    let sql = format!(
        "SELECT {PREVIEW_COLUMNS} FROM media_previews m
         JOIN asset_registry a ON a.id=m.sample_id AND a.version=m.version
         JOIN samples x ON x.id=m.sample_id JOIN packs p ON p.id=x.pack_id
         WHERE x.status='published' AND p.status='published'
           AND m.sample_id IN ({})",
        placeholders.join(",")
    );
    let mut query = sqlx::query(&sql);
    for id in ids {
        query = query.bind(id);
    }
    for row in query.fetch_all(&s.db).await? {
        out.insert(row.get::<String, _>("sample_id"), preview_json(s, &row));
    }
    Ok(out)
}

/// `GET /v1/waveforms/{id}/v4`: multi-resolution waveform (min/max/RMS/bands).
pub async fn waveform_v4(
    State(s): State<AppState>,
    _user: crate::auth::User,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let data: Option<String> = sqlx::query_scalar("SELECT w.data FROM waveform_v4 w
        JOIN media_previews m ON m.content_hash=w.content_hash WHERE m.sample_id=$1")
        .bind(&id)
        .fetch_optional(&s.db)
        .await?;
    match data {
        Some(data) => Ok(Json(serde_json::from_str(&data).map_err(|_| crate::error::ApiError::bad("Corrupt waveform"))?)),
        None => {
            // Not ready yet: move it to the front of the queue.
            if let Ok(Some(version)) = sqlx::query_scalar::<_, String>("SELECT version FROM asset_registry WHERE id=$1")
                .bind(&id).fetch_optional(&s.db).await
            {
                let _ = sqlx::query("UPDATE source_jobs SET next_attempt=$1 WHERE id=$2 AND state IN ('queued','retry')")
                    .bind(NEW_SAMPLE_PRIORITY)
                    .bind(job_id(&id, &version))
                    .execute(&s.db)
                    .await;
            }
            Ok(Json(json!({"status":"pending"})))
        }
    }
}

/// `GET /v1/admin/derive`: instant-preview progress for the Owner console.
pub async fn status(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let now = crate::routes::now();
    let jobs = sqlx::query("SELECT state,count(*) AS n FROM source_jobs WHERE kind=$1 GROUP BY state")
        .bind(JOB)
        .fetch_all(&s.db)
        .await?;
    let count = |state: &str| jobs.iter().find(|r| r.get::<String, _>("state") == state).map_or(0, |r| r.get::<i64, _>("n"));
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM samples s JOIN packs p ON p.id=s.pack_id
        WHERE s.status='published' AND p.status='published'")
        .fetch_one(&s.db)
        .await?;
    let ready: (i64, Option<i64>) = sqlx::query_as("SELECT count(*),CAST(sum(bytes) AS BIGINT) FROM media_previews")
        .fetch_one(&s.db)
        .await?;
    let recent: i64 = sqlx::query_scalar("SELECT count(*) FROM media_previews WHERE created_at>=$1")
        .bind(now - 15 * 60_000)
        .fetch_one(&s.db)
        .await?;
    let failed = sqlx::query("SELECT payload,error FROM source_jobs WHERE kind=$1 AND state='failed' ORDER BY id LIMIT 20")
        .bind(JOB)
        .fetch_all(&s.db)
        .await?
        .iter()
        .map(|r| json!({"sampleId": r.get::<String,_>("payload"), "error": r.get::<String,_>("error")}))
        .collect::<Vec<_>>();
    let remaining = (total - ready.0).max(0);
    let per_minute = recent as f64 / 15.0;
    Ok(Json(json!({
        "enabled": s.config.previews_ready(),
        "total": total,
        "ready": ready.0,
        "storageBytes": ready.1.unwrap_or(0),
        "queued": count("queued") + count("retry"),
        "running": count("running"),
        "failed": count("failed"),
        "failures": failed,
        "perMinute": per_minute,
        "etaMinutes": if per_minute > 0.0 { Some((remaining as f64 / per_minute).ceil() as i64) } else { None },
        "version": env!("R9_GIT_SHA"),
    })))
}

/// `POST /v1/admin/derive/retry`: requeue failed derive jobs.
pub async fn retry(State(s): State<AppState>, crate::rbac::Staff(actor, ..): crate::rbac::Staff<crate::rbac::perm::JobsManage>) -> ApiResult<Json<Value>> {
    let n = sqlx::query("UPDATE source_jobs SET state='queued',attempts=0,next_attempt=$1,error='' WHERE kind=$2 AND state='failed'")
        .bind(crate::routes::now())
        .bind(JOB)
        .execute(&s.db)
        .await?
        .rows_affected();
    crate::admin::audit_now(&s, &actor.sub, "job.retry", JOB, json!({"requeued": n}), "Retried failed instant previews").await?;
    Ok(Json(json!({"requeued": n})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn batch_preview_lookup_serves_only_published_sounds() {
        let (_dir, mut s) = crate::security_tests::setup().await;
        std::sync::Arc::make_mut(&mut s.config).preview_public_url = "https://preview.example".into();
        for (id, pack, pack_status) in [("s-ok", "p-live", "published"), ("s-draft-pack", "p-draft", "draft"), ("s-no-preview", "p-live", "published")] {
            sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$1,$2,0) ON CONFLICT(id) DO NOTHING")
                .bind(pack).bind(pack_status).execute(&s.db).await.unwrap();
            sqlx::query("INSERT INTO samples(id,pack_id,name,filename,bytes,status,created_at) VALUES($1,$2,$1,$1,10,'published',0)")
                .bind(id).bind(pack).execute(&s.db).await.unwrap();
            sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,root_id,version,created_at) VALUES($1,'audio',$1,$2,'r','v1',0)")
                .bind(id).bind(pack).execute(&s.db).await.unwrap();
            if id != "s-no-preview" {
                sqlx::query("INSERT INTO media_previews(sample_id,version,content_hash,object_key,codec,extension,bytes,rate,channels,bits,frames,lufs,peak,created_at)
                    VALUES($1,'v1','h','previews/v1/ab/abc.flac','flac','flac',100,44100,2,24,44100,NULL,0.5,0)")
                    .bind(id).execute(&s.db).await.unwrap();
            }
        }
        let ids: Vec<String> = ["s-ok", "s-draft-pack", "s-no-preview", "unknown"].map(String::from).into();
        let found = published_previews(&s, &ids).await.unwrap();
        assert_eq!(found.keys().collect::<Vec<_>>(), ["s-ok"], "only published sounds with a ready preview");
        assert_eq!(found["s-ok"]["url"], "https://preview.example/previews/v1/ab/abc.flac");
        assert_eq!(found["s-ok"]["frames"], 44100);
        // The same over HTTP: a guest gets the preview but not the original, and a bad token is refused.
        use tower::ServiceExt;
        let app = crate::router(s.clone());
        let call = |path: &str, token: Option<&str>, body: Value| {
            let mut request = axum::http::Request::post(path).header("content-type", "application/json");
            if let Some(token) = token {
                request = request.header("authorization", format!("Bearer {token}"));
            }
            app.clone().oneshot(request.body(axum::body::Body::from(body.to_string())).unwrap())
        };
        let id = "a".repeat(64);
        let lookup = json!({"ids": [id]});
        assert_eq!(call("/v1/previews/lookup", None, lookup.clone()).await.unwrap().status(), 200);
        assert_eq!(call("/v1/previews/lookup", Some("nonsense"), lookup).await.unwrap().status(), 401);
        assert_eq!(call("/v1/playback-grants", None, json!({"sample_id": id})).await.unwrap().status(), 401);
    }

    #[tokio::test]
    async fn jobs_enqueue_once_and_complete_under_the_real_schema() {
        let (_dir, s) = crate::security_tests::setup().await;
        enqueue(&s.db, "sample-a", "v1", true).await.unwrap();
        enqueue(&s.db, "sample-a", "v1", false).await.unwrap(); // idempotent
        let job = job_id("sample-a", "v1");
        let (count, next): (i64, i64) = sqlx::query_as("SELECT count(*),min(next_attempt) FROM source_jobs WHERE id=$1")
            .bind(&job).fetch_one(&s.db).await.unwrap();
        assert_eq!((count, next), (1, NEW_SAMPLE_PRIORITY));
        mark_done(&s.db, &job).await.unwrap();
        let (state, error): (String, String) = sqlx::query_as("SELECT state,error FROM source_jobs WHERE id=$1")
            .bind(&job).fetch_one(&s.db).await.unwrap();
        assert_eq!((state.as_str(), error.as_str()), ("done", ""));
    }

    #[tokio::test]
    async fn a_job_that_keeps_crashing_the_worker_is_quarantined() {
        let (_dir, s) = crate::security_tests::setup().await;
        enqueue(&s.db, "poison", "v1", false).await.unwrap();
        enqueue(&s.db, "healthy", "v1", false).await.unwrap();
        let state = |id: &str| {
            let db = s.db.clone();
            let job = job_id(id, "v1");
            async move {
                sqlx::query_as::<_, (String, i64)>("SELECT state,attempts FROM source_jobs WHERE id=$1")
                    .bind(job).fetch_one(&db).await.unwrap()
            }
        };
        for restart in 1..=CRASH_LIMIT {
            // Simulate the worker dying mid-job on the poison file.
            sqlx::query("UPDATE source_jobs SET state='running' WHERE id=$1")
                .bind(job_id("poison", "v1")).execute(&s.db).await.unwrap();
            let quarantined = recover_interrupted(&s.db).await.unwrap();
            assert_eq!(quarantined, u64::from(restart == CRASH_LIMIT));
        }
        assert_eq!(state("poison").await, ("failed".into(), CRASH_LIMIT));
        assert_eq!(state("healthy").await, ("queued".into(), 0), "other jobs are untouched");
    }

    #[test]
    fn memory_cost_grows_with_original_size() {
        assert_eq!(memory_cost_mib(0), 16);
        assert_eq!(memory_cost_mib(100 * 1_048_576), 816);
    }

    #[test]
    fn bandwidth_budget_scales_with_bytes() {
        assert_eq!(budget_delay(10 * 1_048_576, 5.0 * 1_048_576.0), Duration::from_secs(2));
        assert_eq!(budget_delay(0, 1_048_576.0), Duration::ZERO);
    }

    #[tokio::test]
    async fn status_reports_progress_for_the_owner() {
        let (_dir, s) = crate::security_tests::setup().await;
        enqueue(&s.db, "x", "v1", false).await.unwrap();
        let Json(body) = status(State(s.clone()), crate::rbac::Staff::internal(crate::auth::Claims {
            sub: "owner".into(), exp: u64::MAX, iss: String::new(), email: String::new(),
            aal: "aal1".into(), role: String::new(), amr: String::new(),
        }, crate::rbac::Role::Owner)).await.unwrap();
        assert_eq!(body["queued"], 1);
        assert_eq!(body["ready"], 0);
        assert!(body["total"].as_i64().unwrap() >= 0);
    }

    #[test]
    fn object_keys_are_sharded_and_content_addressed() {
        let hash = "ab".repeat(32);
        assert_eq!(object_key(&hash, "flac"), format!("previews/v1/ab/{hash}.flac"));
    }
}
