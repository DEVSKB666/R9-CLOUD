//! Project Library (Phase 1): a staff-managed catalog of FL Studio project ZIPs.
//!
//! Staff create a project, upload its ZIP straight to object storage with a
//! presigned PUT, then mark it complete — which enqueues a `project-extract`
//! job (see `project_extract.rs`) that unpacks the archive, derives previews and
//! waveforms for each sample, and records the samples, presets and plugins.
//!
//! Everything is gated behind the admin RBAC extractors: reads need `Read`,
//! writes need `CatalogWrite`. Mutations are written to the append-only audit
//! log, which also fans out as a realtime admin event.

use crate::{
    error::{ApiError, ApiResult},
    rbac::{perm, Staff},
    routes::now,
    storage, AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{any::AnyRow, Row};

const MAX_ZIP_BYTES: i64 = 2 * 1024 * 1024 * 1024; // 2 GiB per project upload.

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn project_id_ok(value: &str) -> ApiResult<()> {
    uuid::Uuid::parse_str(value)
        .map(|_| ())
        .map_err(|_| ApiError::bad("Invalid project ID"))
}

fn printable(value: &str, max: usize) -> ApiResult<()> {
    if value.trim().is_empty() || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(ApiError::bad(format!("Use 1–{max} printable characters")));
    }
    Ok(())
}

fn sha256_ok(value: &str) -> ApiResult<()> {
    if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(ApiError::bad("Invalid SHA-256"))
    }
}

/// A short, URL-safe slug from the title (lowercased, non-alphanumerics folded to dashes).
fn slugify(title: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for ch in title.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            dash = false;
        } else if !dash && !slug.is_empty() {
            slug.push('-');
            dash = true;
        }
    }
    slug.trim_matches('-').chars().take(60).collect()
}

fn presign_get(s: &AppState, key: &str) -> Option<String> {
    if key.is_empty() {
        return None;
    }
    storage::presign(&s.config, "GET", key, 900).ok()
}

fn project_json(r: &AnyRow, s: &AppState) -> ApiResult<Value> {
    let cover_key = r.try_get::<Option<String>, _>("cover_object_key")?;
    Ok(json!({
        "id": r.try_get::<String,_>("id")?,
        "title": r.try_get::<String,_>("title")?,
        "slug": r.try_get::<String,_>("slug")?,
        "category": r.try_get::<String,_>("category")?,
        "coverObjectKey": cover_key.clone(),
        "coverUrl": cover_key.as_deref().and_then(|k| presign_get(s, k)),
        "daw": r.try_get::<String,_>("daw")?,
        "dawVersion": r.try_get::<String,_>("daw_version")?,
        "bpm": r.try_get::<Option<f64>,_>("bpm")?,
        "key": r.try_get::<Option<String>,_>("audio_key")?,
        "bytes": r.try_get::<i64,_>("byte_size")?,
        "assetCount": r.try_get::<i64,_>("asset_count")?,
        "sampleCount": r.try_get::<i64,_>("sample_count")?,
        "pluginCount": r.try_get::<i64,_>("plugin_count")?,
        "status": r.try_get::<String,_>("status")?,
        "favorite": r.try_get::<i64,_>("favorite")? != 0,
        "error": r.try_get::<String,_>("error")?,
        "createdAt": r.try_get::<i64,_>("created_at")?,
        "updatedAt": r.try_get::<i64,_>("updated_at")?,
    }))
}

fn asset_json(r: &AnyRow, s: &AppState) -> ApiResult<Value> {
    let preview_key = r.try_get::<Option<String>, _>("preview_object_key")?;
    let mut value = json!({
        "id": r.try_get::<String,_>("id")?,
        "kind": r.try_get::<String,_>("kind")?,
        "filename": r.try_get::<String,_>("filename")?,
        "entryPath": r.try_get::<String,_>("entry_path")?,
        "folderPath": r.try_get::<String,_>("folder_path")?,
        "bytes": r.try_get::<i64,_>("byte_size")?,
        "plugin": r.try_get::<String,_>("plugin_key")?,
        "instrument": r.try_get::<String,_>("instrument")?,
        "soundTypes": serde_json::from_str::<Value>(&r.try_get::<String,_>("sound_types")?).unwrap_or(json!([])),
        "genres": serde_json::from_str::<Value>(&r.try_get::<String,_>("genres")?).unwrap_or(json!([])),
        "duration": r.try_get::<Option<f64>,_>("duration")?,
        "previewState": r.try_get::<String,_>("preview_state")?,
        "previewUrl": preview_key.as_deref().and_then(|k| presign_get(s, k)),
    });
    if let Ok(Some(peaks)) = r.try_get::<Option<String>, _>("wf_peaks") {
        // Base64 of the legacy min/max envelope: one (i8 low, i8 high) pair per bin.
        value["waveform"] = json!(peaks);
    }
    Ok(value)
}

fn plugin_json(r: &AnyRow, s: &AppState) -> ApiResult<Value> {
    let icon_key = r.try_get::<Option<String>, _>("icon_object_key").ok().flatten();
    Ok(json!({
        "pluginKey": r.try_get::<String,_>("plugin_key")?,
        "displayName": r.try_get::<String,_>("display_name")?,
        "kind": r.try_get::<String,_>("kind")?,
        "source": r.try_get::<String,_>("source")?,
        "assetCount": r.try_get::<i64,_>("asset_count")?,
        "iconState": r.try_get::<Option<String>,_>("icon_state").ok().flatten().unwrap_or_else(|| "pending".into()),
        "iconUrl": icon_key.as_deref().and_then(|k| presign_get(s, k)),
    }))
}

async fn enqueue_extract(s: &AppState, project_id: &str) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO source_jobs(id,kind,payload) VALUES($1,'project-extract',$2) \
         ON CONFLICT(id) DO UPDATE SET state='queued',next_attempt=0,attempts=0,error=''",
    )
    .bind(format!("project-extract:{project_id}"))
    .bind(json!({ "projectId": project_id }).to_string())
    .execute(&s.db)
    .await?;
    Ok(())
}

// ---- Create + upload -------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateProject {
    pub title: String,
    #[serde(default)]
    pub category: String,
    pub bytes: i64,
    pub sha256: String,
}

pub async fn create_project(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Json(p): Json<CreateProject>,
) -> ApiResult<Json<Value>> {
    printable(&p.title, 120)?;
    if !p.category.is_empty() {
        printable(&p.category, 60)?;
    }
    if !(1..=MAX_ZIP_BYTES).contains(&p.bytes) {
        return Err(ApiError::bad("Project ZIP is empty or too large"));
    }
    sha256_ok(&p.sha256)?;

    let project = new_id();
    let key = format!("projects/{project}/source.zip");
    let url = storage::presign(&s.config, "PUT", &key, 900)?;
    let ts = now();
    let mut tx = s.db.begin().await?;
    sqlx::query(
        "INSERT INTO projects(id,owner_user_id,title,slug,category,source_object_key,source_sha256,byte_size,status,created_at,updated_at) \
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,'uploading',$9,$9)",
    )
    .bind(&project)
    .bind(&owner.sub)
    .bind(&p.title)
    .bind(slugify(&p.title))
    .bind(&p.category)
    .bind(&key)
    .bind(&p.sha256)
    .bind(p.bytes)
    .bind(ts)
    .execute(&mut *tx)
    .await?;
    crate::admin::audit(&mut tx, &owner.sub, "project.created", &project, Value::Null, json!({"title": p.title}), "Project upload started").await?;
    tx.commit().await?;

    Ok(Json(json!({
        "id": project,
        "uploadUrl": url,
        "headers": {"Content-Type": "application/zip"},
        "expiresIn": 900,
    })))
}

pub async fn complete_project(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let row = sqlx::query("SELECT source_object_key,byte_size,status FROM projects WHERE id=$1")
        .bind(&project)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let key: String = row.try_get("source_object_key")?;
    let expected: i64 = row.try_get("byte_size")?;

    let head = s
        .http
        .head(storage::presign(&s.config, "HEAD", &key, 60)?)
        .send()
        .await
        .map_err(|_| ApiError::bad("Could not verify the uploaded ZIP"))?;
    let got = head
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());
    if !head.status().is_success() || got != Some(expected) {
        return Err(ApiError::bad("Uploaded ZIP is missing or has the wrong size"));
    }

    sqlx::query("UPDATE projects SET status='processing',error='',updated_at=$2 WHERE id=$1")
        .bind(&project)
        .bind(now())
        .execute(&s.db)
        .await?;
    enqueue_extract(&s, &project).await?;
    crate::admin::audit_now(&s, &owner.sub, "project.processing", &project, json!({"status": "processing"}), "Project upload complete").await?;
    Ok(Json(json!({"ok": true, "status": "processing"})))
}

// ---- Read ------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub offset: i64,
}

pub async fn list_projects(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    let limit: i64 = 48;
    let offset = q.offset.max(0);
    let order = match q.sort.as_str() {
        "title" => "title ASC, created_at DESC",
        "oldest" => "created_at ASC",
        "size" => "byte_size DESC, created_at DESC",
        _ => "created_at DESC",
    };
    let like = format!("%{}%", q.q.trim().to_lowercase());
    let rows = sqlx::query(&format!(
        "SELECT * FROM projects \
         WHERE ($1='%%' OR LOWER(title) LIKE $1) \
         AND ($2='' OR category=$2) \
         AND ($3=0 OR favorite=1) \
         ORDER BY {order} LIMIT $4 OFFSET $5",
    ))
    .bind(&like)
    .bind(&q.category)
    .bind(i64::from(q.favorite))
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(&s.db)
    .await?;
    let has_more = rows.len() as i64 > limit;
    let items = rows
        .iter()
        .take(limit as usize)
        .map(|r| project_json(r, &s))
        .collect::<ApiResult<Vec<_>>>()?;
    Ok(Json(json!({
        "items": items,
        "nextOffset": has_more.then_some(offset + limit),
    })))
}

pub async fn get_project(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let row = sqlx::query("SELECT * FROM projects WHERE id=$1")
        .bind(&project)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut value = project_json(&row, &s)?;
    let source_key: String = row.try_get("source_object_key")?;
    value["downloadUrl"] = json!(presign_get(&s, &source_key));
    let share: Option<String> = sqlx::query_scalar("SELECT token FROM project_shares WHERE project_id=$1 AND revoked=0 ORDER BY created_at DESC LIMIT 1")
        .bind(&project)
        .fetch_optional(&s.db)
        .await?;
    value["shareToken"] = json!(share);
    value["shareUrl"] = json!(share.as_deref().map(|t| share_url(&s, t)));
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct AssetQuery {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub offset: i64,
}

pub async fn list_project_assets(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
    Path(project): Path<String>,
    Query(q): Query<AssetQuery>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let limit: i64 = 100;
    let offset = q.offset.max(0);
    let rows = sqlx::query(
        "SELECT a.*, w.peaks AS wf_peaks \
         FROM project_assets a \
         LEFT JOIN project_sample_waveforms pw ON pw.project_asset_id=a.id \
         LEFT JOIN waveform_peak_cache w ON w.content_key=pw.content_key \
         WHERE a.project_id=$1 AND ($2='' OR a.kind=$2) \
         ORDER BY a.kind, a.filename LIMIT $3 OFFSET $4",
    )
    .bind(&project)
    .bind(&q.kind)
    .bind(limit + 1)
    .bind(offset)
    .fetch_all(&s.db)
    .await?;
    let has_more = rows.len() as i64 > limit;
    let items = rows
        .iter()
        .take(limit as usize)
        .map(|r| asset_json(r, &s))
        .collect::<ApiResult<Vec<_>>>()?;
    Ok(Json(json!({
        "items": items,
        "nextOffset": has_more.then_some(offset + limit),
    })))
}

pub async fn list_project_plugins(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let rows = sqlx::query(
        "SELECT pp.*, pi.object_key AS icon_object_key, pi.state AS icon_state \
         FROM project_plugins pp \
         LEFT JOIN plugin_icons pi ON pi.plugin_key=pp.plugin_key \
         WHERE pp.project_id=$1 ORDER BY pp.display_name",
    )
    .bind(&project)
    .fetch_all(&s.db)
    .await?;
    let items = rows.iter().map(|r| plugin_json(r, &s)).collect::<ApiResult<Vec<_>>>()?;
    Ok(Json(json!({ "items": items })))
}

// ---- Mutate ----------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchProject {
    pub title: Option<String>,
    pub category: Option<String>,
    pub favorite: Option<bool>,
}

pub async fn patch_project(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(project): Path<String>,
    Json(p): Json<PatchProject>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let mut tx = s.db.begin().await?;
    let exists = sqlx::query("SELECT id FROM projects WHERE id=$1")
        .bind(&project)
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
    if !exists {
        return Err(ApiError::not_found());
    }
    if let Some(title) = &p.title {
        printable(title, 120)?;
        sqlx::query("UPDATE projects SET title=$2,slug=$3,updated_at=$4 WHERE id=$1")
            .bind(&project)
            .bind(title)
            .bind(slugify(title))
            .bind(now())
            .execute(&mut *tx)
            .await?;
    }
    if let Some(category) = &p.category {
        if !category.is_empty() {
            printable(category, 60)?;
        }
        sqlx::query("UPDATE projects SET category=$2,updated_at=$3 WHERE id=$1")
            .bind(&project)
            .bind(category)
            .bind(now())
            .execute(&mut *tx)
            .await?;
    }
    if let Some(favorite) = p.favorite {
        sqlx::query("UPDATE projects SET favorite=$2,updated_at=$3 WHERE id=$1")
            .bind(&project)
            .bind(i64::from(favorite))
            .bind(now())
            .execute(&mut *tx)
            .await?;
    }
    crate::admin::audit(&mut tx, &owner.sub, "project.updated", &project, Value::Null, json!({"title": p.title, "category": p.category, "favorite": p.favorite}), "Project updated").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn delete_project(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let row = sqlx::query("SELECT source_object_key,cover_object_key FROM projects WHERE id=$1")
        .bind(&project)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;

    // Best-effort removal of stored objects before the row (and its cascade) go.
    for key in [
        row.try_get::<String, _>("source_object_key").unwrap_or_default(),
        row.try_get::<Option<String>, _>("cover_object_key").ok().flatten().unwrap_or_default(),
    ] {
        if !key.is_empty() {
            if let Ok(url) = storage::presign(&s.config, "DELETE", &key, 60) {
                let _ = s.http.delete(url).send().await;
            }
        }
    }

    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM projects WHERE id=$1").bind(&project).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM source_jobs WHERE id=$1").bind(format!("project-extract:{project}")).execute(&mut *tx).await?;
    crate::admin::audit(&mut tx, &owner.sub, "project.deleted", &project, Value::Null, json!({}), "Project deleted").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

pub async fn retry_project(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let exists = sqlx::query("SELECT id FROM projects WHERE id=$1")
        .bind(&project)
        .fetch_optional(&s.db)
        .await?
        .is_some();
    if !exists {
        return Err(ApiError::not_found());
    }
    sqlx::query("UPDATE projects SET status='processing',error='',updated_at=$2 WHERE id=$1")
        .bind(&project)
        .bind(now())
        .execute(&s.db)
        .await?;
    enqueue_extract(&s, &project).await?;
    crate::admin::audit_now(&s, &owner.sub, "project.processing", &project, json!({"status": "processing"}), "Project reprocess requested").await?;
    Ok(Json(json!({"ok": true})))
}

// ---- Public sharing --------------------------------------------------------

fn share_url(s: &AppState, token: &str) -> String {
    format!("{}/share/{token}", s.config.public_api_url.trim_end_matches('/'))
}

/// Create (or return the existing) public read-only share link for a project.
pub async fn create_share(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    let exists = sqlx::query("SELECT id FROM projects WHERE id=$1").bind(&project).fetch_optional(&s.db).await?.is_some();
    if !exists {
        return Err(ApiError::not_found());
    }
    let existing: Option<String> = sqlx::query_scalar("SELECT token FROM project_shares WHERE project_id=$1 AND revoked=0 ORDER BY created_at DESC LIMIT 1")
        .bind(&project)
        .fetch_optional(&s.db)
        .await?;
    let token = match existing {
        Some(token) => token,
        None => {
            let token = uuid::Uuid::new_v4().simple().to_string();
            sqlx::query("INSERT INTO project_shares(token,project_id,created_by,created_at) VALUES($1,$2,$3,$4)")
                .bind(&token).bind(&project).bind(&owner.sub).bind(now())
                .execute(&s.db).await?;
            crate::admin::audit_now(&s, &owner.sub, "project.shared", &project, json!({"shared": true}), "Project share link created").await?;
            token
        }
    };
    Ok(Json(json!({ "token": token, "url": share_url(&s, &token) })))
}

/// Revoke every active share link for a project.
pub async fn revoke_share(
    State(s): State<AppState>,
    Staff(owner, ..): Staff<perm::CatalogWrite>,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    project_id_ok(&project)?;
    sqlx::query("UPDATE project_shares SET revoked=$2 WHERE project_id=$1 AND revoked=0")
        .bind(&project).bind(now())
        .execute(&s.db).await?;
    crate::admin::audit_now(&s, &owner.sub, "project.unshared", &project, json!({"shared": false}), "Project share link revoked").await?;
    Ok(Json(json!({"ok": true})))
}
