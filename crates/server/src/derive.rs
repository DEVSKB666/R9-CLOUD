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
pub const MAX_ORIGINAL_BYTES: u64 = 512 * 1024 * 1024;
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

async fn upload(s: &AppState, key: &str, bytes: Vec<u8>, content_type: &str) -> Result<()> {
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

async fn derive_one(s: &AppState, sample: &str, version: &str) -> Result<u64> {
    let (original, extension) = s.sources.original_bytes(s, sample).await?;
    let fetched = original.len() as u64;
    let derived = tokio::task::spawn_blocking(move || samplevault_library::derive::derive(&original, &extension))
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
    sqlx::query("INSERT INTO media_previews(sample_id,version,content_hash,object_key,codec,extension,bytes,rate,channels,bits,frames,lufs,peak,created_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)")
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
        .bind(derived.frames as i64)
        .bind(derived.lufs)
        .bind(f64::from(derived.peak))
        .bind(crate::routes::now())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(fetched)
}

/// `error` is NOT NULL (default '') in `source_jobs`.
async fn mark_done(db: &sqlx::AnyPool, job: &str) -> Result<()> {
    sqlx::query("UPDATE source_jobs SET state='done',error='' WHERE id=$1").bind(job).execute(db).await?;
    Ok(())
}

async fn work_one(s: &AppState) -> Result<Option<u64>> {
    let row = sqlx::query("SELECT j.id AS job,j.attempts,j.next_attempt,s.id,a.version FROM source_jobs j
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
    match derive_one(s, &sample, &version).await {
        Ok(bytes) => {
            mark_done(&s.db, &job).await?;
            Ok(Some(bytes))
        }
        Err(error) => {
            let attempts = row.get::<i64, _>("attempts");
            let auth = error.is::<crate::sources::DriveReauthRequired>();
            let state = if !auth && attempts >= 6 { "failed" } else { "retry" };
            sqlx::query("UPDATE source_jobs SET state=$1,attempts=$2,next_attempt=$3,error=$4 WHERE id=$5")
                .bind(state)
                .bind(attempts + i64::from(!auth))
                .bind(crate::routes::now() + (30_000_i64 << attempts.min(6)))
                .bind(if auth { "Reconnect Google Drive" } else { "Preview could not be prepared" })
                .bind(&job)
                .execute(&s.db)
                .await?;
            tracing::warn!(%error, sample, "Preview derivation deferred");
            Ok(Some(0))
        }
    }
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
    sqlx::query("UPDATE source_jobs SET state='queued' WHERE kind=$1 AND state='running'")
        .bind(JOB)
        .execute(&s.db)
        .await?;
    let concurrency = std::env::var("DERIVE_CONCURRENCY").ok().and_then(|v| v.parse().ok()).unwrap_or(2usize).clamp(1, 8);
    let backfill_loop = async {
        loop {
            if crate::connections::connected(&s.config) && !crate::connections::rejected(&s.config)? {
                if let Err(error) = backfill(&s).await {
                    tracing::warn!(%error, "Preview backfill deferred");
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
            match work_one(&s).await {
                Ok(Some(_)) => {}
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

/// Preview descriptor for an authorized listener, if the derivative is ready.
pub async fn preview_for(s: &AppState, sample: &str) -> Result<Option<Value>> {
    if s.config.preview_public_url.is_empty() {
        return Ok(None);
    }
    let row = sqlx::query("SELECT m.object_key,m.codec,m.extension,m.bytes,m.rate,m.channels,m.bits,m.frames,m.lufs,m.peak
        FROM media_previews m JOIN asset_registry a ON a.id=m.sample_id AND a.version=m.version WHERE m.sample_id=$1")
        .bind(sample)
        .fetch_optional(&s.db)
        .await?;
    Ok(row.map(|row| {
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
    }))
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn object_keys_are_sharded_and_content_addressed() {
        let hash = "ab".repeat(32);
        assert_eq!(object_key(&hash, "flac"), format!("previews/v1/ab/{hash}.flac"));
    }
}
