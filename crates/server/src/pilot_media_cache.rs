//! Private Owner Pilot audio cache. PostgreSQL holds reservations, never audio.
use crate::{config::Config, AppState};
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{collections::HashMap, sync::{Mutex, OnceLock}, time::Duration};

const GIB: u64 = 1024 * 1024 * 1024;
pub(crate) const PREFIX: u64 = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Tier { Prefix, Archive, Seek }

impl Tier {
    fn name(self) -> &'static str {
        match self { Self::Prefix => "prefix", Self::Archive => "archive", Self::Seek => "seek" }
    }
    fn limit(self) -> u64 {
        match self { Self::Prefix | Self::Archive => 4 * GIB, Self::Seek => 2 * GIB }
    }
}

pub(crate) fn config(s: &AppState) -> Option<Config> {
    if !s.config.owner_pilot || !crate::full_stream::v3() { return None; }
    let config = crate::stream_cache::config(s)?;
    static COORDINATOR: OnceLock<Option<std::fs::File>> = OnceLock::new();
    COORDINATOR.get_or_init(|| claim_writer(s).ok()).as_ref()?;
    Some(config)
}

pub(crate) fn object_key(tier: Tier, id: &str, version: &str, start: u64, bytes: u64) -> String {
    let digest = Sha256::digest(format!("{id}:{version}:{start}:{bytes}"));
    format!("owner-pilot/listen-v3/{}/{}", tier.name(), hex::encode(digest))
}

#[derive(Default)]
struct Activity { readers: usize, writing: bool }

fn activity() -> &'static Mutex<HashMap<String, Activity>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, Activity>>> = OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

pub(crate) struct Lease { key: String, writer: bool }
impl Lease {
    fn take(key: &str, writer: bool) -> Option<Self> {
        let mut all = activity().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = all.entry(key.to_owned()).or_default();
        if entry.writing || (writer && entry.readers > 0) { return None; }
        if writer { entry.writing = true; } else { entry.readers += 1; }
        Some(Self { key: key.to_owned(), writer })
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut all = activity().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = all.get_mut(&self.key) {
            if self.writer { entry.writing = false; } else { entry.readers -= 1; }
            if !entry.writing && entry.readers == 0 { all.remove(&self.key); }
        }
    }
}

fn url(c: &Config, method: &str, key: &str) -> Result<String> {
    crate::storage::presign(c, method, key, 120).map_err(|_| anyhow::anyhow!("Private cache unavailable"))
}

async fn get(s: &AppState, c: &Config, key: &str, start: u64, end: u64) -> Result<Option<(reqwest::Response, Lease)>> {
    let Some(lease) = Lease::take(key, false) else { return Ok(None); };
    let Some(row) = sqlx::query("SELECT bytes,etag FROM pilot_audio_cache WHERE object_key=$1 AND ready=1")
        .bind(key).fetch_optional(&s.db).await? else { return Ok(None); };
    let bytes = row.get::<i64,_>("bytes") as u64;
    let etag = row.get::<String,_>("etag");
    if end < start || end >= bytes { return Ok(None); }
    let response = s.http.get(url(c, "GET", key)?).header("Range", format!("bytes={start}-{end}"))
        .timeout(Duration::from_secs(5)).send().await.map_err(|error| error.without_url())?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        // A missing ready object can be rebuilt. Retain the reservation until a
        // writer removes it, as its key may be temporarily unavailable.
        sqlx::query("UPDATE pilot_audio_cache SET ready=0,accessed_at=$1 WHERE object_key=$2 AND ready=1")
            .bind(crate::routes::now()).bind(key).execute(&s.db).await?;
        return Ok(None);
    }
    ensure!(response.status() == reqwest::StatusCode::PARTIAL_CONTENT
        && response.content_length() == Some(end - start + 1)
        && response.headers().get("etag").and_then(|h| h.to_str().ok()) == Some(etag.as_str())
        && response.headers().get("content-range").and_then(|h| h.to_str().ok()) == Some(format!("bytes {start}-{end}/{bytes}").as_str()),
        "Private cache response did not match reservation");
    // LRU updates are coalesced and never delay audio.
    let state = s.clone();
    let key = key.to_owned();
    tokio::spawn(async move {
        let at = crate::routes::now();
        let _ = sqlx::query("UPDATE pilot_audio_cache SET accessed_at=$1 WHERE object_key=$2 AND ready=1 AND accessed_at<$3")
            .bind(at).bind(key).bind(at - 60_000).execute(&state.db).await;
    });
    Ok(Some((response, lease)))
}

pub(crate) async fn lookup(s: &AppState, tier: Tier, key: &str, start: u64, end: u64) -> Option<(reqwest::Response, Lease)> {
    let c = config(s)?;
    // A ready archive object can seek directly. Give it time to answer rather
    // than falling back too early to serial Drive/deflate work.
    let budget = if matches!(tier, Tier::Archive) { 1200 } else { 450 };
    tokio::time::timeout(Duration::from_millis(budget), get(s, &c, key, start, end))
        .await.ok().and_then(Result::ok).flatten()
}

pub(crate) async fn contains(s: &AppState, key: &str) -> Result<bool> {
    Ok(sqlx::query_scalar::<_, i64>("SELECT ready FROM pilot_audio_cache WHERE object_key=$1")
        .bind(key).fetch_optional(&s.db).await? == Some(1))
}

async fn has_room(s: &AppState, tier: Tier, bytes: u64) -> Result<bool> {
    let used: i64 = sqlx::query_scalar("SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM pilot_audio_cache WHERE tier=$1")
        .bind(tier.name()).fetch_one(&s.db).await?;
    Ok((used as u64).saturating_add(bytes) <= tier.limit())
}

/// Room for one object after another. What is as big as one already refused is
/// refused too: asking adds up the whole cache, and a full one was asked about
/// every sound in the catalog.
pub(crate) async fn still_has_room(s: &AppState, refused: &mut HashMap<Tier, u64>, tier: Tier, bytes: u64) -> bool {
    if refused.get(&tier).is_some_and(|least| bytes >= *least) { return false; }
    let room = has_room(s, tier, bytes).await;
    if matches!(room, Ok(false)) { refused.insert(tier, bytes); }
    room.unwrap_or(false)
}

pub(crate) async fn status(s: &AppState) -> Result<serde_json::Value> {
    let mut tiers = serde_json::json!({});
    let mut bytes = 0;
    let mut objects = 0;
    for row in sqlx::query("SELECT tier,COUNT(*) AS entries,CAST(SUM(bytes) AS BIGINT) AS bytes
        FROM pilot_audio_cache GROUP BY tier").fetch_all(&s.db).await? {
        let tier: String = row.get("tier");
        let used: i64 = row.get("bytes");
        let entries: i64 = row.get("entries");
        bytes += used;
        objects += entries;
        tiers[tier] = serde_json::json!({"bytes":used,"objects":entries});
    }
    Ok(serde_json::json!({"bytes":bytes,"objects":objects,"limit":10*GIB,"tiers":tiers}))
}

async fn delete(s: &AppState, c: &Config, key: &str) -> Result<()> {
    let response = s.http.delete(url(c, "DELETE", key)?).timeout(Duration::from_secs(5))
        .send().await.map_err(|e| e.without_url())?;
    ensure!(response.status().is_success() || response.status() == reqwest::StatusCode::NOT_FOUND, "Private cache eviction failed");
    sqlx::query("DELETE FROM pilot_audio_cache WHERE object_key=$1").bind(key).execute(&s.db).await?;
    Ok(())
}

pub(crate) fn claim_writer(s: &AppState) -> Result<std::fs::File> {
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true)
        .open(s.config.cloud_data_dir.join(".pilot-media-cache.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    Ok(lock)
}

pub(crate) async fn store(s: &AppState, tier: Tier, key: String, bytes: u64, body: reqwest::Body) -> Result<()> {
    let Some(c) = config(s) else { return Ok(()); };
    if bytes == 0 || bytes > tier.limit() { return Ok(()); }
    let Some(_lease) = Lease::take(&key, true) else { return Ok(()); };
    static WRITES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    static QUOTA: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let Ok(_slot) = WRITES.try_acquire() else { return Ok(()); };
    {
        let _quota = QUOTA.lock().await;
        let now = crate::routes::now();
        let settle = now - 300_000;
        if let Some(row) = sqlx::query("SELECT ready,accessed_at FROM pilot_audio_cache WHERE object_key=$1")
            .bind(&key).fetch_optional(&s.db).await? {
            if row.get::<i64,_>("ready") == 1 || row.get::<i64,_>("accessed_at") >= settle { return Ok(()); }
            delete(s, &c, &key).await?;
        }
        let mut used = sqlx::query_scalar::<_,i64>("SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM pilot_audio_cache WHERE tier=$1")
            .bind(tier.name()).fetch_one(&s.db).await? as u64;
        while used + bytes > tier.limit() {
            let old = sqlx::query("SELECT object_key,bytes FROM pilot_audio_cache WHERE tier=$1 AND (ready=1 OR accessed_at<$2)
                ORDER BY accessed_at LIMIT 32").bind(tier.name()).bind(settle).fetch_all(&s.db).await?;
            let mut removed = false;
            for row in old {
                let old_key = row.get::<String,_>("object_key");
                if let Some(_evict) = Lease::take(&old_key, true) {
                    delete(s, &c, &old_key).await?;
                    used -= row.get::<i64,_>("bytes") as u64;
                    removed = true;
                    if used + bytes <= tier.limit() { break; }
                }
            }
            if !removed { return Ok(()); }
        }
        sqlx::query("INSERT INTO pilot_audio_cache(object_key,tier,bytes,accessed_at,ready,etag) VALUES($1,$2,$3,$4,0,'')")
            .bind(&key).bind(tier.name()).bind(bytes as i64).bind(now).execute(&s.db).await?;
    }
    let response = s.http.put(url(&c, "PUT", &key)?).header("Content-Length", bytes)
        .timeout(Duration::from_secs(120)).body(body).send().await.map_err(|e| e.without_url())?;
    ensure!(response.status().is_success(), "Private cache upload failed");
    let etag = response.headers().get("etag").and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() < 128).context("Private cache ETag missing")?;
    sqlx::query("UPDATE pilot_audio_cache SET ready=1,etag=$1,accessed_at=$2 WHERE object_key=$3")
        .bind(etag).bind(crate::routes::now()).bind(key).execute(&s.db).await?;
    Ok(())
}
