//! Re-runs stored analyses once when the code that made them gets better.
//!
//! What a worker reads out of a file is stored and not read again, so a fixed
//! parser or decoder would only help new uploads. Each analyser has a version
//! here; raise it together with a fix that changes results. The first worker to
//! start with a higher version than the stored one queues the affected work
//! again, in the transaction that records the version: it happens exactly once
//! however many workers start, and again from scratch if it fails half-way.

use crate::{routes::now, AppState};
use anyhow::{anyhow, Result};
use serde_json::{json, Value};

/// What `project_extract` reads from a project ZIP.
/// 2: FL 25.2+ projects, plugins named from their state, key from notes.
/// 3: sample copies and pictures stored where only the preview bucket exists.
const PROJECT_ANALYSIS: i64 = 3;
/// Which audio files the decoders accept.
/// 2: WAVs with a padded `fmt ` chunk, and Ogg Vorbis inside a WAV.
const AUDIO_DECODER: i64 = 2;

/// Sounds whose analysis failed because the decoder refused the file. Other
/// failures (Drive access, a preview that is not bit-identical) are left alone.
const UNDECODED: &str = "((kind='waveform-v3' AND error='Waveform source could not be read') \
    OR (kind='preview' AND error LIKE 'Unsupported%audio file%') \
    OR (kind='derive-v1' AND error LIKE '%Unsupported audio file%'))";

/// Record `version` for `key` unless it, or a later one, is recorded already.
/// True for the one caller that moved it forward.
async fn claim(tx: &mut sqlx::Transaction<'_, sqlx::Any>, key: &str, version: i64) -> Result<bool> {
    let moved = sqlx::query(
        "INSERT INTO app_settings(key,value,updated_by,updated_at) VALUES($1,$2,'system',$3) \
         ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at \
         WHERE CAST(app_settings.value AS BIGINT)<CAST(excluded.value AS BIGINT)",
    )
    .bind(key)
    .bind(version.to_string())
    .bind(now())
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(moved == 1)
}

/// Queue every finished project again. Returns how many.
pub(crate) async fn projects(s: &AppState) -> Result<u64> {
    let mut tx = s.db.begin().await?;
    if !claim(&mut tx, "analysis.project_version", PROJECT_ANALYSIS).await? {
        return Ok(0);
    }
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM projects WHERE status IN ('ready','failed') AND source_object_key<>'' ORDER BY id")
        .fetch_all(&mut *tx)
        .await?;
    for id in &ids {
        sqlx::query("UPDATE projects SET status='processing',error='',updated_at=$2 WHERE id=$1")
            .bind(id)
            .bind(now())
            .execute(&mut *tx)
            .await?;
        crate::projects::enqueue_extract(&mut *tx, id).await.map_err(|e| anyhow!("{e:?}"))?;
    }
    // Pictures that were given up on get a new chance; found ones are kept.
    sqlx::query("UPDATE plugin_icons SET state='pending',attempts=0,next_attempt=0 WHERE state IN ('none','pending')")
        .execute(&mut *tx)
        .await?;
    if !ids.is_empty() {
        crate::admin::audit(&mut tx, "system", "project.processing", "projects", Value::Null, json!({"projects": ids.len(), "version": PROJECT_ANALYSIS}), "Project analysis improved")
            .await
            .map_err(|e| anyhow!("{e:?}"))?;
    }
    tx.commit().await?;
    Ok(ids.len() as u64)
}

/// Queue the sounds an older decoder refused again. Returns how many jobs.
pub(crate) async fn audio(s: &AppState) -> Result<u64> {
    let mut tx = s.db.begin().await?;
    if !claim(&mut tx, "analysis.audio_version", AUDIO_DECODER).await? {
        return Ok(0);
    }
    // Before the jobs change: they say which sounds failed for this reason.
    sqlx::query(&format!(
        "UPDATE samples SET analysis_state='pending' WHERE analysis_state='failed' \
         AND id IN (SELECT payload FROM source_jobs WHERE kind IN ('waveform-v3','derive-v1') AND state='failed' AND {UNDECODED})"
    ))
    .execute(&mut *tx)
    .await?;
    let jobs = sqlx::query(&format!("UPDATE source_jobs SET state='queued',attempts=0,next_attempt=0,error='' WHERE state='failed' AND {UNDECODED}"))
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if jobs > 0 {
        crate::admin::audit(&mut tx, "system", "job.reanalyze", "library", Value::Null, json!({"jobs": jobs, "version": AUDIO_DECODER}), "Audio decoder improved")
            .await
            .map_err(|e| anyhow!("{e:?}"))?;
    }
    tx.commit().await?;
    Ok(jobs)
}

/// Log the outcome; a failure never stops the worker, which tries again the
/// next time it starts.
pub(crate) fn report(what: &str, outcome: Result<u64>) {
    match outcome {
        Ok(0) => {}
        Ok(queued) => tracing::info!(what, queued, "Queued older results for re-analysis"),
        Err(error) => tracing::warn!(%error, what, "Re-analysis was not queued"),
    }
}
