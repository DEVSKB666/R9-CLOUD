//! Plugin pictures for the Project Library.
//!
//! Every plugin a project depends on gets a picture, keyed by `plugin_key`
//! globally so one picture serves every project that uses that plugin.
//!
//! * Automatic: a background worker looks each new plugin up with the Serper
//!   image search the catalog already uses for pack covers, downloads the
//!   first usable result through the SSRF-guarded fetcher (public HTTPS only,
//!   every redirect re-checked), accepts only PNG/JPEG/WebP checked by their
//!   magic bytes and at most 2 MiB, and stores it in object storage. Only
//!   plugins a project actually references are searched.
//! * Manual: staff can upload a picture for any plugin at any time; it always
//!   replaces the automatic one, and the worker never touches it.
//!
//! Without a Serper key nothing is searched and the UI shows an initials badge.

use crate::{
    admin,
    error::{ApiError, ApiResult},
    rbac::{perm, Staff},
    routes::now,
    storage, AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_ICON_BYTES: i64 = 2 * 1024 * 1024; // 2 MiB per plugin logo.

fn plugin_key_ok(key: &str) -> ApiResult<()> {
    if !key.is_empty() && key.len() <= 64 && key.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        Ok(())
    } else {
        Err(ApiError::bad("Invalid plugin key"))
    }
}

fn sha256_ok(value: &str) -> ApiResult<()> {
    if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(ApiError::bad("Invalid SHA-256"))
    }
}

fn icon_ext(content_type: &str) -> Option<&'static str> {
    match content_type {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "image/svg+xml" => Some("svg"),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IconUpload {
    pub bytes: i64,
    pub sha256: String,
    pub content_type: String,
}

/// Start a custom icon upload for a plugin: validate, presign a PUT, record the
/// icon as uploading. The staff member uploads the bytes directly to storage.
pub async fn upload_plugin_icon(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(key): Path<String>,
    Json(p): Json<IconUpload>,
) -> ApiResult<Json<Value>> {
    plugin_key_ok(&key)?;
    sha256_ok(&p.sha256)?;
    if !(1..=MAX_ICON_BYTES).contains(&p.bytes) {
        return Err(ApiError::bad("Icon is empty or larger than 2 MB"));
    }
    let ext = icon_ext(&p.content_type).ok_or_else(|| ApiError::bad("Use a PNG, JPEG, WebP or SVG image"))?;
    let object_key = format!("plugin-icons/{key}.{ext}");
    let url = storage::presign_project(&s.config, "PUT", &object_key, 900)?;
    sqlx::query(
        "INSERT INTO plugin_icons(plugin_key,display_name,object_key,source_url,state,created_at,updated_at) \
         VALUES($1,$1,$2,'','uploading',$3,$3) ON CONFLICT(plugin_key) DO UPDATE SET object_key=excluded.object_key,state='uploading',updated_at=excluded.updated_at",
    )
    .bind(&key)
    .bind(&object_key)
    .bind(now())
    .execute(&s.db)
    .await?;
    admin::audit_now(&s, &owner.sub, "plugin.icon.uploading", &key, json!({ "objectKey": object_key }), "Plugin icon upload started").await?;
    Ok(Json(json!({
        "uploadUrl": url,
        "headers": { "Content-Type": p.content_type },
        "expiresIn": 900,
    })))
}

/// Confirm the uploaded bytes are in place and mark the icon ready. The
/// project.updated event refreshes any open Project Library tab.
pub async fn complete_plugin_icon(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(key): Path<String>,
) -> ApiResult<Json<Value>> {
    plugin_key_ok(&key)?;
    let object_key: String = sqlx::query_scalar("SELECT object_key FROM plugin_icons WHERE plugin_key=$1")
        .bind(&key)
        .fetch_optional(&s.db)
        .await?
        .flatten()
        .filter(|k: &String| !k.is_empty())
        .ok_or_else(ApiError::not_found)?;
    let head = s
        .http
        .head(storage::presign_project(&s.config, "HEAD", &object_key, 60)?)
        .send()
        .await
        .map_err(|_| ApiError::bad("Could not verify the uploaded icon"))?;
    if !head.status().is_success() {
        return Err(ApiError::bad("Uploaded icon is missing"));
    }
    sqlx::query("UPDATE plugin_icons SET state='ready',updated_at=$2 WHERE plugin_key=$1")
        .bind(&key)
        .bind(now())
        .execute(&s.db)
        .await?;
    admin::audit_now(&s, &owner.sub, "plugin.icon.ready", &key, json!({ "state": "ready" }), "Plugin icon updated").await?;
    Ok(Json(json!({ "ok": true })))
}

// ---- Automatic pictures ----------------------------------------------------

use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

/// Searches per plugin before it is left to a manual upload.
const MAX_SEARCH_ATTEMPTS: i64 = 3;
/// Image searches per UTC day (each costs one Serper credit).
const DAILY_SEARCHES: i64 = 60;
static SEARCH_DAY: AtomicI64 = AtomicI64::new(0);
static SEARCHES_TODAY: AtomicI64 = AtomicI64::new(0);

/// The stored extension and content type of a raster image, from its magic
/// bytes. SVG and anything else are refused: a fetched file is untrusted.
fn image_kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(("png", "image/png"))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

fn search_query(name: &str, native: bool) -> String {
    if native {
        format!("{name} FL Studio plugin")
    } else {
        format!("{name} VST plugin")
    }
}

/// Results whose title or page mention more of the plugin's name come first;
/// the search engine's own order breaks ties.
fn rank(name: &str, mut candidates: Vec<crate::cover_search::Candidate>) -> Vec<crate::cover_search::Candidate> {
    let tokens: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(str::to_owned)
        .collect();
    candidates.sort_by_key(|c| {
        let hay = format!("{} {}", c.title, c.source).to_lowercase();
        std::cmp::Reverse(tokens.iter().filter(|t| hay.contains(t.as_str())).count())
    });
    candidates
}

/// Search, download and store a picture for one plugin. Returns the object key
/// and the page the picture came from.
async fn find_picture(s: &AppState, api_key: &str, key: &str, name: &str, native: bool) -> anyhow::Result<(String, String)> {
    let data: Value = s
        .http
        .post(crate::cover_search::serper_url())
        .timeout(std::time::Duration::from_secs(30))
        .header("X-API-KEY", api_key)
        .json(&json!({ "q": search_query(name, native), "num": 10 }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    for candidate in rank(name, crate::cover_search::parse_candidates(&data)).into_iter().take(4) {
        let Ok(bytes) = crate::cover_search::fetch_image(&candidate.image).await else { continue };
        if bytes.len() as i64 > MAX_ICON_BYTES {
            continue;
        }
        let Some((ext, content_type)) = image_kind(&bytes) else { continue };
        let object_key = format!("plugin-icons/{key}.{ext}");
        let url = storage::presign_project(&s.config, "PUT", &object_key, 900).map_err(|e| anyhow::anyhow!("presign PUT: {e:?}"))?;
        let put = s.http.put(url).header("content-type", content_type).body(bytes).send().await?;
        anyhow::ensure!(put.status().is_success(), "object storage rejected the picture ({})", put.status());
        return Ok((object_key, candidate.source));
    }
    anyhow::bail!("no usable picture in the search results")
}

/// Resolve the oldest pending plugin picture. Returns whether there was work.
async fn resolve_one(s: &AppState) -> anyhow::Result<bool> {
    use sqlx::Row;
    // A search costs a credit: never spend one with nowhere to put the picture.
    if !storage::project_storage_ready(&s.config) {
        return Ok(false);
    }
    let Some(api_key) = crate::cover_search::key(s).await? else { return Ok(false) };
    let now_ms = now();
    if now_ms < crate::cover_search::KEY_REFUSED_UNTIL.load(Relaxed) {
        return Ok(false);
    }
    let day = now_ms / 86_400_000;
    if SEARCH_DAY.swap(day, Relaxed) != day {
        SEARCHES_TODAY.store(0, Relaxed);
    }
    if SEARCHES_TODAY.load(Relaxed) >= DAILY_SEARCHES {
        return Ok(false);
    }
    // Only plugins a project references: stale rows (e.g. from older, wrong
    // analyses) are never searched.
    let Some(row) = sqlx::query(
        "SELECT pi.plugin_key, pi.display_name, pi.attempts, \
         CAST(CASE WHEN EXISTS(SELECT 1 FROM project_plugins pp WHERE pp.plugin_key=pi.plugin_key AND pp.source='native') THEN 1 ELSE 0 END AS BIGINT) AS native \
         FROM plugin_icons pi \
         WHERE pi.state='pending' AND pi.next_attempt<=$1 \
         AND EXISTS(SELECT 1 FROM project_plugins pp WHERE pp.plugin_key=pi.plugin_key) \
         ORDER BY pi.created_at LIMIT 1",
    )
    .bind(now_ms)
    .fetch_optional(&s.db)
    .await?
    else {
        return Ok(false);
    };
    let key: String = row.try_get("plugin_key")?;
    let name: String = row.try_get("display_name")?;
    let attempts: i64 = row.try_get::<i64, _>("attempts")? + 1;
    let native = row.try_get::<i64, _>("native")? == 1;

    let claimed = sqlx::query("UPDATE plugin_icons SET state='searching',attempts=$2,updated_at=$3 WHERE plugin_key=$1 AND state='pending'")
        .bind(&key)
        .bind(attempts)
        .bind(now_ms)
        .execute(&s.db)
        .await?
        .rows_affected();
    if claimed != 1 {
        return Ok(true);
    }
    SEARCHES_TODAY.fetch_add(1, Relaxed);

    // Every update below only applies while still 'searching', so a manual
    // upload made meanwhile wins.
    match find_picture(s, &api_key, &key, &name, native).await {
        Ok((object_key, source_url)) => {
            sqlx::query("UPDATE plugin_icons SET object_key=$2,source_url=$3,state='ready',next_attempt=0,updated_at=$4 WHERE plugin_key=$1 AND state='searching'")
                .bind(&key)
                .bind(&object_key)
                .bind(&source_url)
                .bind(now())
                .execute(&s.db)
                .await?;
            let _ = admin::audit_now(s, "system", "plugin.icon.ready", &key, json!({ "state": "ready", "source": "search" }), "Plugin picture found").await;
        }
        Err(error) => {
            if let Some(status) = crate::cover_search::refused(&error) {
                // The key is wrong, out of credits or rate limited: rest, and
                // do not count this against the plugin.
                crate::cover_search::KEY_REFUSED_UNTIL.store(now() + 6 * 3600 * 1000, Relaxed);
                tracing::warn!(status, "Serper refused the plugin picture search");
                sqlx::query("UPDATE plugin_icons SET state='pending',attempts=$2 WHERE plugin_key=$1 AND state='searching'")
                    .bind(&key)
                    .bind(attempts - 1)
                    .execute(&s.db)
                    .await?;
            } else {
                tracing::info!(%error, plugin = %name, "No plugin picture yet");
                let (state, next) = if attempts >= MAX_SEARCH_ATTEMPTS {
                    ("none", 0)
                } else {
                    ("pending", now() + 3_600_000 * 4_i64.pow((attempts - 1) as u32))
                };
                sqlx::query("UPDATE plugin_icons SET state=$2,next_attempt=$3,updated_at=$4 WHERE plugin_key=$1 AND state='searching'")
                    .bind(&key)
                    .bind(state)
                    .bind(next)
                    .bind(now())
                    .execute(&s.db)
                    .await?;
            }
        }
    }
    Ok(true)
}

/// Background worker that finds pictures for newly recorded plugins.
pub fn start(s: AppState) {
    tokio::spawn(async move {
        // A search cut short by a restart goes back to the queue.
        let _ = sqlx::query("UPDATE plugin_icons SET state='pending' WHERE state='searching'").execute(&s.db).await;
        loop {
            let pause = match resolve_one(&s).await {
                Ok(true) => 2,
                Ok(false) => 30,
                Err(error) => {
                    tracing::warn!(%error, "Plugin picture search deferred");
                    30
                }
            };
            tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
        }
    });
}

#[cfg(test)]
mod picture_tests {
    use super::*;

    #[test]
    fn only_raster_images_are_accepted() {
        assert_eq!(image_kind(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]), Some(("png", "image/png")));
        assert_eq!(image_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(("jpg", "image/jpeg")));
        assert_eq!(image_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some(("webp", "image/webp")));
        assert_eq!(image_kind(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>"), None);
        assert_eq!(image_kind(b"<html>"), None);
    }

    #[test]
    fn results_naming_the_plugin_rank_first() {
        let c = |title: &str, source: &str| crate::cover_search::Candidate { image: String::new(), title: title.into(), source: source.into() };
        let ranked = rank("FabFilter Pro-Q 3", vec![c("Studio photo", "https://a.example/x"), c("FabFilter Pro-Q 3 review", "https://b.example/pro-q-3")]);
        assert_eq!(ranked[0].title, "FabFilter Pro-Q 3 review");
        assert_eq!(search_query("Sytrus", true), "Sytrus FL Studio plugin");
        assert_eq!(search_query("Sylenth1", false), "Sylenth1 VST plugin");
    }
}
