//! Bounded cover decoding; normalized images live in private object storage.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::{ensure, Context, Result};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use r9_cloud_library::cloud::{content_version, DriveFile, WatchRoot};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{fs, io::{Cursor, Read, Write}, path::PathBuf};
const BUCKET: &str = "samplevault-covers";
const MAX_BYTES: usize = 10 * 1024 * 1024;
const LOCAL_LIMIT: u64 = 256 * 1024 * 1024;
const NORMALIZED_LIMIT: u64 = 2 * 1024 * 1024;

fn local_store(s: &AppState) -> bool {
    s.config.owner_pilot && !s.config.storage_ready()
}

#[derive(Deserialize)]
pub struct LibraryQuery {
    q: Option<String>,
    offset: Option<i64>,
}

pub async fn library(
    State(s): State<AppState>,
    _: crate::rbac::Staff<crate::rbac::perm::Read>,
    Query(query): Query<LibraryQuery>,
) -> ApiResult<Json<Value>> {
    let search = query.q.unwrap_or_default();
    if search.chars().count() > 120 {
        return Err(ApiError::bad("Cover search is too long"));
    }
    let offset = query.offset.unwrap_or(0).clamp(0, 100_000);
    let rows = sqlx::query(
        "WITH usage AS (
            SELECT DISTINCT l.cover_asset_id AS cover_id,p.id AS pack_id,p.title
            FROM asset_cover_links l JOIN asset_registry a ON a.id=l.asset_id JOIN packs p ON p.id=a.pack_id
            UNION
            SELECT c.id,p.id,p.title FROM cover_assets c
            JOIN metadata_overrides m ON m.field='coverAssetId' AND m.value=('\"'||c.id||'\"')
            JOIN packs p ON m.logical_key=('pack:'||p.id)
        )
        SELECT c.id,c.created_at,n.value AS filename,MIN(u.title) AS pack_title,COUNT(u.pack_id) AS pack_count
        FROM cover_assets c LEFT JOIN usage u ON u.cover_id=c.id
        LEFT JOIN metadata_overrides n ON n.logical_key=('cover:'||c.id) AND n.field='filename'
        GROUP BY c.id,c.created_at,n.value
        HAVING LOWER(c.id) LIKE $1 OR LOWER(n.value) LIKE $1 OR COALESCE(MAX(CASE WHEN LOWER(u.title) LIKE $1 THEN 1 ELSE 0 END),0)=1
        ORDER BY c.created_at DESC,c.id LIMIT 61 OFFSET $2",
    ).bind(format!("%{}%", search.trim().to_lowercase()))
        .bind(offset).fetch_all(&s.db).await?;
    let items = rows.iter().take(60).map(|row| json!({
        "id": row.get::<String, _>("id"),
        "createdAt": row.get::<i64, _>("created_at"),
        "filename": row.get::<Option<String>, _>("filename").and_then(|value| serde_json::from_str::<String>(&value).ok()),
        "packTitle": row.get::<Option<String>, _>("pack_title"),
        "packCount": row.get::<i64, _>("pack_count"),
    })).collect::<Vec<_>>();
    Ok(Json(json!({ "covers": items, "nextOffset": (rows.len() > 60).then_some(offset + 60) })))
}

fn local_image(dir: &std::path::Path, id: &str, edge: u16) -> Result<PathBuf> {
    ensure!(r9_cloud_library::cloud::valid_sha(id), "Invalid cover identity");
    let path = dir.join(format!("{id}-{edge}.webp"));
    ensure!(!dir.is_symlink() && !path.is_symlink(), "Unsafe cover path");
    Ok(path)
}

fn persist_local(dir: &std::path::Path, id: &str, small: &[u8], large: &[u8]) -> Result<()> {
    let images = [(local_image(dir, id, 256)?, small), (local_image(dir, id, 1024)?, large)];
    let mut options = fs::DirBuilder::new();
    options.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        options.mode(0o700);
    }
    options.create(dir)?;
    let lock_path = dir.join(".write.lock");
    ensure!(!lock_path.is_symlink(), "Unsafe cover quota lock");
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(lock_path)?;
    fs2::FileExt::lock_exclusive(&lock)?;
    let mut used = 0u64;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let metadata = entry.path().symlink_metadata()?;
        if metadata.is_file() {
            if entry.file_name().to_string_lossy().starts_with(".cover-write-") {
                fs::remove_file(entry.path())?;
            } else {
                used += metadata.len();
            }
        }
    }
    let needed = images.iter().filter(|(path, _)| !path.is_file())
        .map(|(_, bytes)| bytes.len() as u64).sum::<u64>();
    ensure!(used + needed <= LOCAL_LIMIT, "Private cover store is full");
    for (path, bytes) in images {
        if !path.is_file() {
            let mut temp = tempfile::Builder::new().prefix(".cover-write-").tempfile_in(dir)?;
            temp.write_all(bytes)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(path)?;
        }
    }
    Ok(())
}
pub fn image_file(name: &str) -> bool {
    matches!(
        std::path::Path::new(name)
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "jpg" | "jpeg" | "png" | "webp"
    )
}
pub async fn discover(s: &AppState, root: &WatchRoot, file: &DriveFile) -> Result<()> {
    if !image_file(&file.name) || file.trashed {
        return Ok(());
    }
    let size = file.size.parse::<u64>().unwrap_or(0);
    if size == 0 || size > MAX_BYTES as u64 {
        return Ok(());
    }
    let version = content_version(file);
    let id = hex::encode(Sha256::digest(format!(
        "cover:{}:{}:{version}",
        root.id, file.id
    )));
    sqlx::query("INSERT INTO cover_candidates(id,root_id,file_id,folder_id,name,version,payload) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(id) DO UPDATE SET state=CASE WHEN cover_candidates.state='failed' THEN 'pending' ELSE cover_candidates.state END,attempts=CASE WHEN cover_candidates.state='failed' THEN 0 ELSE cover_candidates.attempts END").bind(id).bind(&root.id).bind(&file.id).bind(file.parents.first().cloned().unwrap_or_default()).bind(&file.name).bind(version).bind(serde_json::to_string(file)?).execute(&s.db).await?;
    Ok(())
}
pub(crate) fn normalize(bytes: Vec<u8>) -> Result<(Vec<u8>, Vec<u8>)> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_BYTES,
        "Cover must be at most 10 MB"
    );
    let reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    let format = reader.format().context("Unsupported image")?;
    ensure!(
        matches!(
            format,
            image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP
        ),
        "Use JPEG, PNG or WebP"
    );
    let (w, h) = reader.into_dimensions()?;
    ensure!(
        w > 0 && h > 0 && (w as u64) * (h as u64) <= 16_000_000,
        "Cover exceeds 16 megapixels"
    );
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    limits.max_image_width = Some(16_000);
    limits.max_image_height = Some(16_000);
    reader.limits(limits);
    let image = reader.decode()?;
    let encode = |edge: u32| -> Result<Vec<u8>> {
        let resized = image.thumbnail(edge, edge);
        let mut out = Cursor::new(Vec::new());
        resized.write_to(&mut out, image::ImageFormat::WebP)?;
        let out = out.into_inner();
        ensure!(
            out.len() <= 2 * 1024 * 1024,
            "Normalized cover exceeds limit"
        );
        Ok(out)
    };
    Ok((encode(256)?, encode(1024)?))
}
fn storage(s: &AppState, method: reqwest::Method, path: &str) -> Result<reqwest::RequestBuilder> {
    ensure!(
        !s.config.supabase_url.is_empty() && !s.config.supabase_secret_key.is_empty(),
        "Configure private Supabase cover storage first"
    );
    let mut request = s
        .http
        .request(
            method,
            format!("{}/storage/v1/{path}", s.config.supabase_url),
        )
        .header("apikey", &s.config.supabase_secret_key);
    if s.config.supabase_secret_key.starts_with("eyJ") {
        request = request.bearer_auth(&s.config.supabase_secret_key);
    }
    Ok(request)
}
pub async fn ensure_bucket(s: &AppState) -> Result<()> {
    let response = storage(s, reqwest::Method::GET, &format!("bucket/{BUCKET}"))?
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        let response=storage(s,reqwest::Method::POST,"bucket")?.json(&json!({"id":BUCKET,"name":BUCKET,"public":false,"file_size_limit":2*1024*1024,"allowed_mime_types":["image/webp"]})).send().await?;
        ensure!(
            response.status().is_success() || response.status() == reqwest::StatusCode::CONFLICT,
            "Could not create private cover bucket"
        );
    } else {
        let data: Value = response.error_for_status()?.json().await?;
        ensure!(data["public"] == false, "Cover bucket must be private");
    }
    let verified: Value = storage(s, reqwest::Method::GET, &format!("bucket/{BUCKET}"))?
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    ensure!(verified["public"] == false, "Cover bucket must be private");
    Ok(())
}
pub(crate) fn configured(s: &AppState) -> bool {
    if s.config.vps_auth.is_some() {
        s.config.storage_ready() || local_store(s)
    } else {
        !s.config.supabase_secret_key.is_empty()
    }
}

fn r2_key(key: &str) -> String {
    format!("samplevault-covers/{key}")
}

pub async fn store(s: &AppState, bytes: Vec<u8>) -> Result<String> {
    let (small, large) = tokio::task::spawn_blocking(move || normalize(bytes)).await??;
    let id = hex::encode(Sha256::digest(&large));
    let using_local_store = local_store(s);
    if !using_local_store && sqlx::query("SELECT id FROM cover_assets WHERE id=$1")
        .bind(&id)
        .fetch_optional(&s.db)
        .await?
        .is_some()
    {
        return Ok(id);
    }
    if s.config.vps_auth.is_none() {
        ensure_bucket(s).await?;
    }
    let small_key = format!("{id}/256.webp");
    let large_key = format!("{id}/1024.webp");
    let sh = hex::encode(Sha256::digest(&small));
    let lh = hex::encode(Sha256::digest(&large));
    if using_local_store {
        let dir = s.config.cloud_data_dir.join("pack-covers");
        let identity = id.clone();
        tokio::task::spawn_blocking(move || persist_local(&dir, &identity, &small, &large)).await??;
    } else {
        for (key, data) in [(&small_key, small), (&large_key, large)] {
            let request = if s.config.vps_auth.is_some() {
                let url = crate::storage::presign(&s.config, "PUT", &r2_key(key), 120)
                    .map_err(|_| anyhow::anyhow!("Configure private cover storage"))?;
                s.http.put(url)
            } else {
                storage(s, reqwest::Method::POST, &format!("object/{BUCKET}/{key}"))?
                    .header("x-upsert", "true")
            };
            request.header("content-type", "image/webp").body(data)
                .send().await.map_err(|error| error.without_url())?
                .error_for_status().map_err(|error| error.without_url())?;
        }
    }
    sqlx::query("INSERT INTO cover_assets(id,small_key,large_key,small_sha256,large_sha256,created_at) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(id) DO NOTHING").bind(&id).bind(small_key).bind(large_key).bind(sh).bind(lh).bind(crate::routes::now()).execute(&s.db).await?;
    Ok(id)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Upload {
    data: String,
    filename: Option<String>,
}
pub async fn upload(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(input): Json<Upload>,
) -> ApiResult<Json<Value>> {
    if input.data.len() > 14 * 1024 * 1024 {
        return Err(ApiError::bad("Cover exceeds 10 MB"));
    }
    let filename = input.filename.as_deref().map(str::trim).filter(|name| !name.is_empty());
    if filename.is_some_and(|name| name.chars().count() > 255 || name.contains(['/', '\\']) || name.chars().any(char::is_control)) {
        return Err(ApiError::bad("Invalid cover filename"));
    }
    if !configured(&s) {
        return Err(ApiError::config("Cover storage"));
    }
    let bytes = STANDARD
        .decode(input.data)
        .map_err(|_| ApiError::bad("Invalid cover encoding"))?;
    let id = store(&s, bytes)
        .await
        .map_err(|e| ApiError::bad(e.to_string()))?;
    let mut tx = s.db.begin().await?;
    if let Some(filename) = filename {
        sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at)
            VALUES($1,'filename',$2,$3,$4) ON CONFLICT(logical_key,field) DO NOTHING")
            .bind(format!("cover:{id}")).bind(json!(filename).to_string()).bind(&owner.sub)
            .bind(crate::routes::now()).execute(&mut *tx).await?;
    }
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "cover.uploaded",
        &id,
        json!({}),
        json!({"coverAssetId":id}),
        "Owner uploaded cover artwork",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"coverAssetId":id})))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    pub(crate) cover_asset_id: Option<String>,
}
pub(crate) async fn select(
    s: &AppState,
    owner: &str,
    id: &str,
    pack: bool,
    cover: Option<String>,
) -> ApiResult<()> {
    if let Some(value) = &cover {
        if sqlx::query("SELECT id FROM cover_assets WHERE id=$1")
            .bind(value)
            .fetch_optional(&s.db)
            .await?
            .is_none()
        {
            return Err(ApiError::bad("Cover not found"));
        }
    }
    let row = if pack {
        sqlx::query("SELECT id AS logical_key FROM packs WHERE id=$1")
            .bind(id)
            .fetch_optional(&s.db)
            .await?
    } else {
        sqlx::query("SELECT logical_key FROM asset_registry WHERE id=$1")
            .bind(id)
            .fetch_optional(&s.db)
            .await?
    }
    .ok_or_else(ApiError::not_found)?;
    let logical = if pack {
        format!("pack:{id}")
    } else {
        row.try_get::<String, _>("logical_key")?
    };
    let mut tx = s.db.begin().await?;
    if let Some(cover) = &cover {
        sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES($1,'coverAssetId',$2,$3,$4) ON CONFLICT(logical_key,field) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at").bind(&logical).bind(json!(cover).to_string()).bind(owner).bind(crate::routes::now()).execute(&mut *tx).await?;
    } else {
        sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 AND field='coverAssetId'")
            .bind(logical)
            .execute(&mut *tx)
            .await?;
    }
    crate::metadata::audit_tx(
        &mut tx,
        owner,
        "cover.selected",
        id,
        json!({}),
        json!({"coverAssetId":cover}),
        "Owner changed catalog artwork",
    )
    .await?;
    tx.commit().await?;
    let ids = if pack {
        sqlx::query("SELECT id FROM asset_registry WHERE pack_id=$1")
            .bind(id)
            .fetch_all(&s.db)
            .await?
            .into_iter()
            .filter_map(|r| r.try_get::<String, _>("id").ok())
            .collect()
    } else {
        vec![id.to_owned()]
    };
    for id in ids {
        crate::metadata::sync_asset(s, &id).await?;
    }
    Ok(())
}
pub async fn select_asset(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(id): Path<String>,
    Json(input): Json<Selection>,
) -> ApiResult<Json<Value>> {
    select(&s, &owner.sub, &id, false, input.cover_asset_id).await?;
    Ok(Json(json!({"ok":true})))
}
pub async fn select_pack(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(id): Path<String>,
    Json(input): Json<Selection>,
) -> ApiResult<Json<Value>> {
    select(&s, &owner.sub, &id, true, input.cover_asset_id).await?;
    Ok(Json(json!({"ok":true})))
}
pub(crate) async fn matching(s: &AppState, id: &str) -> Result<Vec<sqlx::any::AnyRow>> {
    let Some(row) = sqlx::query("SELECT root_id,file_id FROM asset_registry WHERE id=$1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
    else {
        return Ok(vec![]);
    };
    let root: String = row.try_get("root_id")?;
    let file_id: String = row.try_get("file_id")?;
    let Ok((_, file, _)) = s.sources.catalog.resource(&file_id) else {
        return Ok(vec![]);
    };
    let parent = file.parents.first().cloned().unwrap_or_default();
    let pack_folder = s
        .sources
        .catalog
        .resource(&file_id)
        .ok()
        .and_then(|(watch, _, _)| s.sources.catalog.context(&watch, &parent).ok().flatten())
        .and_then(|context| context.pack_id.rsplit(':').next().map(str::to_owned))
        .unwrap_or_default();
    let mut folders = std::collections::BTreeSet::from([parent.clone(), pack_folder]);
    let mut current = parent.clone();
    for _ in 0..32 {
        let Ok((watch, node, _)) = s.sources.catalog.resource(&current) else {
            break;
        };
        let Some(above) = node.parents.first() else {
            break;
        };
        if above == &watch.id {
            break;
        }
        let Ok((_, ancestor, _)) = s.sources.catalog.resource(above) else {
            break;
        };
        if crate::pack_registry::is_packs_folder(&ancestor.name) {
            break;
        }
        if !folders.insert(above.clone()) {
            break;
        }
        current = above.clone();
    }
    let filters = folders
        .iter()
        .enumerate()
        .map(|(i, _)| format!("folder_id=${}", i + 3))
        .collect::<Vec<_>>()
        .join(" OR ");
    let sql=format!("SELECT * FROM cover_candidates WHERE root_id=$1 AND ({filters}) ORDER BY CASE WHEN folder_id=$2 THEN 0 ELSE 1 END,name,id LIMIT 100");
    let mut query = sqlx::query(&sql).bind(root).bind(parent);
    for folder in folders {
        query = query.bind(folder);
    }
    let rows = query.fetch_all(&s.db).await?;
    Ok(rows
        .into_iter()
        .filter(|r| {
            let file = r.try_get::<String, _>("file_id").unwrap_or_default();
            let version = r.try_get::<String, _>("version").unwrap_or_default();
            s.sources
                .catalog
                .resource(&file)
                .is_ok_and(|(root, current, _)| {
                    root.enabled && content_version(&current) == version
                })
        })
        .collect())
}
fn stem(name: &str) -> &str {
    std::path::Path::new(name).file_stem().and_then(|value| value.to_str()).unwrap_or("")
}

pub(crate) fn cover_rank(name: &str, title: &str, allow_generic: bool) -> Option<u8> {
    let name = r9_cloud_library::taxonomy::words(stem(name));
    let title = r9_cloud_library::taxonomy::words(title);
    let name = name.trim();
    let title = title.trim();
    let generic = ["cover", "folder", "front", "artwork", "cover art", "front cover"];
    if !title.is_empty() && (name == title || generic.iter().any(|word| {
        name.strip_prefix(title).and_then(|suffix| suffix.strip_prefix(' ')) == Some(*word)
    })) {
        return Some(0);
    }
    (allow_generic && generic.contains(&name)).then_some(1)
}

pub async fn drive_cover(s: &AppState, id: &str) -> Result<Option<String>> {
    let ranked = drive_ranked(s, id).await?;
    let Some((best, cover, _)) = ranked.first() else { return Ok(None) };
    let ambiguous = ranked.iter().any(|(rank, other, _)| rank == best && other != cover);
    Ok((!ambiguous && !cover.is_empty()).then(|| cover.clone()))
}

/// Drive images that tie for the best name match (two or more different
/// images): name and cover asset of each, for the AI to choose from.
pub(crate) async fn drive_ties(s: &AppState, id: &str) -> Result<Vec<(String, String)>> {
    let ranked = drive_ranked(s, id).await?;
    let Some((best, _, _)) = ranked.first() else { return Ok(vec![]) };
    let mut ties: Vec<(String, String)> = Vec::new();
    for (rank, cover, name) in &ranked {
        if rank == best && !cover.is_empty() && !ties.iter().any(|(_, c)| c == cover) {
            ties.push((name.clone(), cover.clone()));
        }
    }
    Ok(if ties.len() > 1 { ties } else { vec![] })
}

/// Drive images in the sound's folder (or its pack folder) that are named like
/// the pack's cover, best first: (rank, cover asset, file name).
async fn drive_ranked(s: &AppState, id: &str) -> Result<Vec<(u8, String, String)>> {
    let Some(asset) = sqlx::query("SELECT a.root_id,a.file_id,p.title FROM asset_registry a
        JOIN packs p ON p.id=a.pack_id WHERE a.id=$1").bind(id).fetch_optional(&s.db).await?
    else { return Ok(vec![]); };
    let root_id: String = asset.try_get("root_id")?;
    let file_id: String = asset.try_get("file_id")?;
    let title: String = asset.try_get("title")?;
    let Ok((root, file, _)) = s.sources.catalog.resource(&file_id) else { return Ok(vec![]); };
    if root.id != root_id { return Ok(vec![]); }
    let Some(parent) = file.parents.first() else { return Ok(vec![]); };
    let Some(context) = s.sources.catalog.context(&root, parent)? else { return Ok(vec![]); };
    let pack_folder = context.pack_id.rsplit(':').next().unwrap_or("");
    let mut ranked: Vec<(u8, String, String)> = Vec::new();
    for row in matching(s, id).await? {
        let folder: String = row.try_get("folder_id")?;
        let name: String = row.try_get("name")?;
        let in_pack = !pack_folder.is_empty() && pack_folder != root.id && folder == pack_folder
            && r9_cloud_library::taxonomy::words(&context.pack) == r9_cloud_library::taxonomy::words(&title);
        if &folder != parent && !in_pack { continue; }
        let in_source_folder = &folder == parent && folder != root.id && !file.zip()
            && r9_cloud_library::taxonomy::words(&context.pack) == r9_cloud_library::taxonomy::words(&title);
        let Some(rank) = cover_rank(&name, &title, in_pack || in_source_folder) else { continue; };
        // The main pack artwork wins over an equally generic subfolder image.
        let rank = rank * 2 + u8::from(!in_pack);
        let cover: String = row.try_get::<Option<String>, _>("cover_asset_id")?.unwrap_or_default();
        ranked.push((rank, cover, name));
    }
    ranked.sort_by_key(|(rank, _, _)| *rank);
    Ok(ranked)
}
pub async fn auto_cover(s: &AppState, id: &str) -> Result<Option<String>> {
    if let Some(cover) = drive_cover(s, id).await? {
        return Ok(Some(cover));
    }
    crate::cover_search::fallback(s, id).await
}
pub async fn candidates(
    State(s): State<AppState>,
    _owner: crate::rbac::Staff<crate::rbac::perm::Read>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let rows = matching(&s, &id).await?;
    Ok(Json(
        json!({"candidates":rows.into_iter().map(|r|json!({"id":r.try_get::<String,_>("id").unwrap_or_default(),"source":"drive","filename":r.try_get::<String,_>("name").unwrap_or_default(),"coverAssetId":r.try_get::<String,_>("cover_asset_id").ok().filter(|v|!v.is_empty()),"status":r.try_get::<String,_>("state").unwrap_or_default()})).collect::<Vec<_>>()}),
    ))
}
async fn published_cover(s: &AppState, id: &str) -> ApiResult<sqlx::any::AnyRow> {
    // A guessed image ID alone grants no access. Resolve only covers of published assets.
    sqlx::query("SELECT c.small_key,c.small_sha256 FROM cover_assets c WHERE c.id=$1 AND EXISTS(
        SELECT 1 FROM asset_cover_links l JOIN asset_registry a ON a.id=l.asset_id
        JOIN packs k ON k.id=a.pack_id
        LEFT JOIN samples x ON x.id=a.id LEFT JOIN presets p ON p.id=a.id
        WHERE l.cover_asset_id=c.id AND k.status='published' AND
        ((x.status='published' AND x.cover_asset_id=c.id) OR p.status='published'))")
        .bind(id).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)
}

/// A published pack's cover. Public like the catalog it belongs to: the app
/// shows covers before sign-in. Only covers of published packs are served
/// (`published_cover`), never staff uploads.
pub async fn pilot_image(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Response<Body>> {
    if !local_store(&s) || !r9_cloud_library::cloud::valid_sha(&id) {
        return Err(ApiError::not_found());
    }
    let row = published_cover(&s, &id).await?;
    let hash: String = row.try_get("small_sha256")?;
    local_thumbnail(&s, &id, hash).await
}

async fn local_thumbnail(s: &AppState, id: &str, hash: String) -> ApiResult<Response<Body>> {
    let path = local_image(&s.config.cloud_data_dir.join("pack-covers"), id, 256)?;
    let expected = hash.clone();
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(NORMALIZED_LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= NORMALIZED_LIMIT, "Stored cover exceeds limit");
        ensure!(hex::encode(Sha256::digest(&bytes)) == expected, "Stored cover checksum mismatch");
        Ok(bytes)
    }).await.map_err(anyhow::Error::from)??;
    thumbnail_response(bytes, hash)
}

fn thumbnail_response(bytes: Vec<u8>, hash: String) -> ApiResult<Response<Body>> {
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "image/webp")
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::ETAG, format!("\"{hash}\""))
        .body(Body::from(bytes))
        .map_err(anyhow::Error::from)?)
}

pub async fn signed(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if local_store(&s) {
        return Err(ApiError::not_found());
    }
    let row = published_cover(&s, &id).await?;
    Ok(Json(signed_thumbnail(&s, &row).await?))
}

async fn signed_thumbnail(s: &AppState, row: &sqlx::any::AnyRow) -> ApiResult<Value> {
    let key: String = row.try_get("small_key")?;
    if s.config.vps_auth.is_some() {
        let url = crate::storage::presign(&s.config, "GET", &r2_key(&key), 120)?;
        return Ok(json!({"url":url,"sha256":row.try_get::<String,_>("small_sha256")?,"contentType":"image/webp"}));
    }
    let data: Value = storage(
        &s,
        reqwest::Method::POST,
        &format!("object/sign/{BUCKET}/{key}"),
    )?
    .json(&json!({"expiresIn":120}))
    .send()
    .await
    .map_err(|_| ApiError::config("Cover storage"))?
    .error_for_status()
    .map_err(|_| ApiError::config("Cover storage"))?
    .json()
    .await
    .map_err(|_| ApiError::bad("Invalid storage response"))?;
    let path = data["signedURL"]
        .as_str()
        .or(data["signedUrl"].as_str())
        .ok_or_else(|| ApiError::bad("Storage did not return a signed URL"))?;
    let base = url::Url::parse(&format!("{}/storage/v1/", s.config.supabase_url))
        .map_err(|_| ApiError::config("Supabase"))?;
    let url = if path.starts_with("/object/") {
        base.join(&format!("{}/storage/v1{path}", s.config.supabase_url))
    } else {
        base.join(path)
    }
    .map_err(|_| ApiError::bad("Invalid signed cover URL"))?;
    if url.origin() != base.origin() || !url.path().starts_with("/storage/v1/object/sign/") {
        return Err(ApiError::bad("Invalid signed cover origin"));
    }
    Ok(json!({"url":url.to_string(),"sha256":row.try_get::<String,_>("small_sha256")?,"contentType":"image/webp"}))
}

/// Staff can preview saved covers before they are assigned or published.
pub async fn library_image(
    State(s): State<AppState>,
    _: crate::rbac::Staff<crate::rbac::perm::Read>,
    Path(id): Path<String>,
) -> ApiResult<Response<Body>> {
    if !r9_cloud_library::cloud::valid_sha(&id) {
        return Err(ApiError::not_found());
    }
    let row = sqlx::query("SELECT small_key,small_sha256 FROM cover_assets WHERE id=$1")
        .bind(&id).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)?;
    let hash: String = row.try_get("small_sha256")?;
    if local_store(&s) {
        return local_thumbnail(&s, &id, hash).await;
    }
    let manifest = signed_thumbnail(&s, &row).await?;
    let url = manifest["url"].as_str().context("Missing cover URL")?;
    let response = s.http.get(url).timeout(std::time::Duration::from_secs(10)).send().await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| anyhow::Error::from(error.without_url()))?;
    let bytes = crate::sampledrive::bounded_body(response, NORMALIZED_LIMIT as usize).await?;
    if hex::encode(Sha256::digest(&bytes)) != hash {
        return Err(anyhow::anyhow!("Stored cover checksum mismatch").into());
    }
    thumbnail_response(bytes, hash)
}
pub fn start(s: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if !configured(&s) || crate::connections::rejected(&s.config).unwrap_or(true) {
                continue;
            }
            if let Err(e) = work_one(&s).await {
                tracing::warn!(error=%e,"Cover normalization deferred");
            }
        }
    });
}

pub async fn seed_drive_images(s: &AppState) -> Result<()> {
    for root in s.sources.catalog.roots()?.into_iter().filter(|root| root.enabled) {
        let images = {
            let db = s.sources.catalog.library.connect()?;
            let mut query = db.prepare(
                "SELECT payload FROM drive_nodes WHERE root_id=?1 AND removed=0
                 AND (lower(path) GLOB '*.jpg' OR lower(path) GLOB '*.jpeg'
                      OR lower(path) GLOB '*.png' OR lower(path) GLOB '*.webp')"
            )?;
            let rows = query.query_map([&root.id], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for payload in images {
            let file: DriveFile = serde_json::from_str(&payload)?;
            discover(s, &root, &file).await?;
        }
    }
    Ok(())
}
async fn sync_folder_assets(s: &AppState, root: &str, folder: &str) -> Result<()> {
    // The canonical pack ID can differ from the original Drive folder identity.
    // Join on source file identity so renames, merges and restored packs still match.
    let files = {
        let db = s.sources.catalog.library.connect()?;
        let mut query = db.prepare(
            "SELECT n.file_id FROM drive_nodes n
             WHERE n.root_id=?1 AND n.removed=0 AND (
                n.parent_id=?2 OR EXISTS(
                    SELECT 1 FROM drive_nodes f WHERE f.root_id=n.root_id AND f.file_id=?2
                    AND f.removed=0 AND instr(n.path,f.path || '/')=1
                )
             )",
        )?;
        let rows = query.query_map([root, folder], |r| r.get::<_, String>(0))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for batch in files.chunks(crate::sources::SOURCE_FILE_BATCH) {
        let parameters = crate::sources::file_parameters(2, batch.len());
        let statement = format!(
            "SELECT id FROM asset_registry WHERE root_id=$1 AND file_id IN ({parameters})"
        );
        let mut query = sqlx::query_scalar::<_, String>(&statement).bind(root);
        for file in batch {
            query = query.bind(file);
        }
        for asset in query.fetch_all(&s.db).await? {
            crate::metadata::sync_asset(s, &asset).await?;
        }
    }
    Ok(())
}

pub(crate) async fn backfill_ready_folders(s: &AppState) -> Result<u64> {
    let rows = sqlx::query("SELECT DISTINCT root_id,folder_id FROM cover_candidates
        WHERE state='ready' AND cover_asset_id IS NOT NULL AND cover_asset_id!=''")
        .fetch_all(&s.db).await?;
    for row in &rows {
        sync_folder_assets(s, &row.try_get::<String, _>("root_id")?,
            &row.try_get::<String, _>("folder_id")?).await?;
    }
    Ok(rows.len() as u64)
}

pub(crate) async fn work_one(s: &AppState) -> Result<()> {
    let Some(row) =
        sqlx::query("SELECT * FROM cover_candidates WHERE state='pending' AND next_attempt<=$1 ORDER BY next_attempt,id LIMIT 1")
            .bind(crate::routes::now()).fetch_optional(&s.db)
            .await?
    else {
        return Ok(());
    };
    let id: String = row.try_get("id")?;
    let file: DriveFile = serde_json::from_str(&row.try_get::<String, _>("payload")?)?;
    let result = async {
        let (root, current, _) = s.sources.catalog.resource(&file.id)?;
        ensure!(
            root.enabled && content_version(&current) == content_version(&file),
            "Cover source is stale"
        );
        let cover: Option<String> = row.try_get("cover_asset_id")?;
        if cover.as_deref().is_none_or(str::is_empty) {
            let response = s.http
                .get(format!("{}/files/{}", s.sources.api(), file.id))
                .query(&[("alt", "media"), ("supportsAllDrives", "true")])
                .bearer_auth(s.sources.token(s).await?)
                .send().await.map_err(|e| e.without_url())?
                .error_for_status().map_err(|e| e.without_url())?;
            let bytes = crate::sampledrive::bounded_body(response, MAX_BYTES).await?;
            let cover = store(s, bytes).await?;
            sqlx::query("UPDATE cover_candidates SET cover_asset_id=$1 WHERE id=$2")
                .bind(cover).bind(&id).execute(&s.db).await?;
        }
        let folder: String = row.try_get("folder_id")?;
        sync_folder_assets(s, &root.id, &folder).await?;
        sqlx::query("UPDATE cover_candidates SET state='ready' WHERE id=$1")
            .bind(&id).execute(&s.db).await?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(error) = result {
        if !error.is::<crate::sources::DriveReauthRequired>() {
            let attempts = row.try_get::<i64, _>("attempts")?;
            sqlx::query("UPDATE cover_candidates SET state=$1,attempts=attempts+1,next_attempt=$2 WHERE id=$3")
                .bind(if attempts >= 7 { "failed" } else { "pending" })
                .bind(crate::routes::now() + (30_i64 << attempts.min(7)) * 1000)
                .bind(id).execute(&s.db).await?;
        }
        return Err(error);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_normalization_strips_metadata() {
        let img = image::DynamicImage::new_rgb8(1200, 600);
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        let (small, large) = normalize(out.into_inner()).unwrap();
        assert_eq!(image::load_from_memory(&small).unwrap().width(), 256);
        assert_eq!(image::load_from_memory(&large).unwrap().width(), 1024);
        assert!(normalize(b"not-an-image".to_vec()).is_err());
    }

    #[test]
    fn artwork_requires_exact_edition_or_explicit_cover_name_inside_the_pack() {
        let title = "Oliver Power Tools Sample Pack II";
        assert_eq!(cover_rank("Oliver Power Tools Sample Pack II Cover.jpg", title, false), Some(0));
        assert_eq!(cover_rank("Oliver Power Tools Sample Pack III Cover.jpg", title, true), None);
        assert_eq!(cover_rank("promo-screenshot.png", title, true), None);
        assert_eq!(cover_rank("Cover.png", title, false), None);
        assert_eq!(cover_rank("Cover.png", title, true), Some(1));
    }

    #[test]
    fn pilot_cover_files_are_private_and_content_addressed() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("covers");
        let id = hex::encode(Sha256::digest(b"large"));
        persist_local(&dir, &id, b"small", b"large").unwrap();
        persist_local(&dir, &id, b"small", b"large").unwrap();
        assert_eq!(fs::read(local_image(&dir, &id, 256).unwrap()).unwrap(), b"small");
        assert!(local_image(&dir, "../arbitrary", 256).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }
}

/// Import existing, normalized covers after restoring the catalog metadata.
pub async fn import_vps_covers(s: &AppState, directory: &std::path::Path) -> Result<()> {
    anyhow::ensure!(s.config.vps_auth.is_some() && configured(s), "Configure private VPS cover storage first");
    let directory = directory.canonicalize()?;
    let rows = sqlx::query("SELECT id,small_key,large_key,small_sha256,large_sha256 FROM cover_assets ORDER BY id")
        .fetch_all(&s.db).await?;
    let mut copies = Vec::new();
    for row in rows {
        let id: String = row.try_get("id")?;
        anyhow::ensure!(r9_cloud_library::cloud::valid_sha(&id), "Invalid cover ID in restored catalog");
        for (size, key_column, hash_column) in [
            ("256", "small_key", "small_sha256"),
            ("1024", "large_key", "large_sha256"),
        ] {
            let key: String = row.try_get(key_column)?;
            anyhow::ensure!(key == format!("{id}/{size}.webp"), "Invalid restored cover path");
            let path = directory.join(&key).canonicalize().context("A normalized cover is missing from the export")?;
            anyhow::ensure!(path.starts_with(&directory) && path.is_file()
                && std::fs::metadata(&path)?.len() <= 2 * 1024 * 1024, "Invalid cover file");
            let sha: String = row.try_get(hash_column)?;
            anyhow::ensure!(r9_cloud_library::library::hash_file(&path)? == sha, "Restored cover checksum mismatch");
            copies.push((key, path, sha));
        }
    }
    for (key, path, sha) in &copies {
        let data = tokio::fs::read(path).await?;
        anyhow::ensure!(data.len() <= 2 * 1024 * 1024 && hex::encode(Sha256::digest(&data)) == *sha, "Cover changed during migration");
        let url = crate::storage::presign(&s.config, "PUT", &r2_key(key), 120)
            .map_err(|_| anyhow::anyhow!("Unable to sign cover migration"))?;
        s.http.put(url).header("content-type","image/webp").body(data)
            .timeout(std::time::Duration::from_secs(20))
            .send().await.map_err(|error| error.without_url())?
            .error_for_status().map_err(|error| error.without_url())?;
    }
    println!("Verified and migrated {} normalized cover files", copies.len());
    Ok(())
}
