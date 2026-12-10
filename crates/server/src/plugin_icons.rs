//! Custom plugin icons (Phase 2).
//!
//! The Project Library shows a logo for every plugin a project depends on. By
//! default the UI renders a generated initials badge; staff can upload a real
//! logo per plugin here. Icons are keyed by `plugin_key` globally, so one
//! upload applies to every project that references that plugin.
//!
//! Automatic fetching of vendor logos from the web is intentionally not done:
//! it raises SSRF and licensing concerns. Staff upload the artwork they are
//! entitled to use instead.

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
    let url = storage::presign(&s.config, "PUT", &object_key, 900)?;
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
        .head(storage::presign(&s.config, "HEAD", &object_key, 60)?)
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
