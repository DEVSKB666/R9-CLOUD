//! FL Studio presets are opaque assets, separate from the audio pipeline.
use crate::{
    auth::User,
    error::{ApiError, ApiResult},
    remote_audio::RemoteAudio,
    AppState,
};
use anyhow::{ensure, Context, Result};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use hmac::{Hmac, Mac};
use r9_cloud_library::{
    cloud::{content_version, DriveFile, WatchRoot},
    library::hash_file,
    preset::{self, Inspection, MAX_PRESET_BYTES},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{io::Read, path::PathBuf, sync::OnceLock};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetQuery {
    pub text: String,
    pub preset_type: Option<String>,
    pub pack_id: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub async fn discover(
    s: &AppState,
    root: &WatchRoot,
    file: &DriveFile,
    _changed: bool,
) -> Result<()> {
    if crate::management::excluded(s, &root.id, &file.id).await? {
        return Ok(());
    }
    if !file.name.to_ascii_lowercase().ends_with(".fst") || file.trashed {
        return Ok(());
    }
    let size = file.size.parse::<u64>()?;
    ensure!(
        size > 0 && size <= MAX_PRESET_BYTES,
        "Preset exceeds 512 MB"
    );
    let context = file
        .parents
        .iter()
        .find_map(|p| s.sources.catalog.context(root, p).ok().flatten())
        .context("Preset is outside the selected root")?;
    let version = content_version(file);
    let id = hex::encode(Sha256::digest(
        format!("preset:{}:{}:{}", root.id, file.id, version).as_bytes(),
    ));
    let own = hex::encode(Sha256::digest(context.pack_id.as_bytes()));
    let existing = crate::pack_registry::pack_titles(s, [own.clone(), crate::pack_registry::identity(&context.pack).0]).await?;
    let pack = match crate::pack_registry::folder_home(s, &context.pack_id).await? {
        Some(home) => home,
        None => crate::pack_registry::arriving_pack(&context.pack, &context.pack_id, false, &existing),
    };
    let pack = crate::pack_registry::resolve(s, &pack).await?;
    let mut title = context.pack.clone();
    if let Some(row) =
        sqlx::query("SELECT value FROM metadata_overrides WHERE logical_key=$1 AND field='name'")
            .bind(format!("pack:{pack}"))
            .fetch_optional(&s.db)
            .await?
    {
        if let Ok(name) = serde_json::from_str::<String>(&row.try_get::<String, _>("value")?) {
            title = name;
        }
    }
    let _writer = if s.config.database_url.starts_with("sqlite:") {
        Some(s.sources.publication.lock().await)
    } else {
        None
    };
    let mut tx = if s.config.database_url.starts_with("sqlite:") {
        s.db.begin_with("BEGIN IMMEDIATE").await?
    } else {
        s.db.begin().await?
    };
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$2,'published',$3) ON CONFLICT(id) DO UPDATE SET title=CASE WHEN EXISTS(SELECT 1 FROM metadata_overrides WHERE logical_key='pack:'||excluded.id AND field='name') THEN packs.title ELSE excluded.title END,status=COALESCE((SELECT CASE WHEN state='published' THEN 'published' ELSE 'draft' END FROM pack_lifecycle WHERE pack_id=excluded.id),'published')")
        .bind(&pack).bind(title).bind(chrono::Utc::now().timestamp_millis()).execute(&mut *tx).await?;
    sqlx::query("UPDATE presets SET status='removed' WHERE id IN (SELECT preset_id FROM preset_sources WHERE root_id=$1 AND file_id=$2) AND id!=$3")
        .bind(&root.id).bind(&file.id).bind(&id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO presets(id,pack_id,name,filename,inspection,bytes,version,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(id) DO UPDATE SET filename=excluded.filename,status='published'")
        .bind(&id).bind(&pack).bind(file.name.trim_end_matches(".fst").trim_end_matches(".FST")).bind(&file.name)
        .bind(serde_json::to_string(&Inspection::default())?).bind(size as i64).bind(&version).bind(chrono::Utc::now().timestamp_millis()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO preset_sources(preset_id,root_id,file_id,payload) VALUES($1,$2,$3,$4) ON CONFLICT(preset_id) DO UPDATE SET payload=excluded.payload")
        .bind(&id).bind(&root.id).bind(&file.id).bind(serde_json::to_string(file)?).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,root_id,file_id,version,created_at) VALUES($1,'preset',$2,$3,$4,$5,$6,$7) ON CONFLICT(id) DO NOTHING")
        .bind(&id).bind(format!("drive:{}:{}", root.id,file.id)).bind(&pack).bind(&root.id).bind(&file.id).bind(version).bind(chrono::Utc::now().timestamp_millis()).execute(&mut *tx).await?;
    tx.commit().await?;
    if let Some(origin) = crate::drive_extract::origin(s, &file.id).await? {
        sqlx::query("UPDATE asset_registry SET logical_key=$1 WHERE id=$2")
            .bind(origin["logicalKey"].as_str())
            .bind(&id)
            .execute(&s.db)
            .await?;
    }
    let base = json!({"id":id,"name":std::path::Path::new(&file.name).file_stem().unwrap_or_default().to_string_lossy(),"filename":file.name,"packId":pack,"pack":context.pack,"tags":[],"assetKind":"preset","categoryIds":crate::metadata::auto_categories(&root.id,file)});
    crate::metadata::record_base(s, &id, &base).await?;
    crate::metadata::sync_asset(s, &id).await?;
    Ok(())
}

pub(crate) async fn reconcile_root(s: &AppState, root: &str, files: Option<&[String]>) -> Result<()> {
    if let Some(files) = files {
        for batch in files.chunks(crate::sources::SOURCE_FILE_BATCH) {
            reconcile_batch(s, root, Some(batch)).await?;
        }
        Ok(())
    } else {
        reconcile_batch(s, root, None).await
    }
}

async fn reconcile_batch(s: &AppState, root: &str, files: Option<&[String]>) -> Result<()> {
    let mut sql = "SELECT p.id,a.file_id,p.version FROM presets p JOIN preset_sources a ON a.preset_id=p.id WHERE p.status='published' AND a.root_id=$1".to_owned();
    if let Some(files) = files {
        let slots = crate::sources::file_parameters(2, files.len());
        sql.push_str(&format!(" AND a.file_id IN ({slots})"));
    }
    let mut query = sqlx::query(&sql).bind(root);
    for id in files.into_iter().flatten() {
        query = query.bind(id);
    }
    let rows = query.fetch_all(&s.db).await?;
    let missing = {
        use rusqlite::OptionalExtension;
        let db = s.sources.catalog.library.connect()?;
        let mut statement = db.prepare("SELECT n.payload FROM drive_nodes n JOIN drive_watches w ON w.id=n.root_id WHERE n.root_id=?1 AND n.file_id=?2 AND n.removed=0 AND w.enabled=1 AND w.removed=0")?;
        let mut missing = Vec::new();
        for row in rows {
            let file: String = row.try_get("file_id")?;
            let version: String = row.try_get("version")?;
            let current: Option<String> = statement.query_row(rusqlite::params![root, file], |row| row.get(0)).optional()?;
            let active = current.as_deref().and_then(|payload| serde_json::from_str::<DriveFile>(payload).ok()).is_some_and(|file| {
                file.name.to_ascii_lowercase().ends_with(".fst") && content_version(&file) == version
            });
            if !active {
                missing.push(row.try_get::<String, _>("id")?);
            }
        }
        missing
    };
    for id in missing {
        sqlx::query("UPDATE presets SET status='removed' WHERE id=$1 AND status='published'")
            .bind(id)
            .execute(&s.db)
            .await?;
    }
    Ok(())
}

pub(crate) fn preset_json(row: &sqlx::any::AnyRow) -> ApiResult<Value> {
    let inspection: Inspection =
        serde_json::from_str(&row.try_get::<String, _>("inspection")?).unwrap_or_default();
    let mut out = serde_json::to_value(inspection).unwrap_or_default();
    for (key, column) in [
        ("id", "id"),
        ("name", "name"),
        ("filename", "filename"),
        ("packId", "pack_id"),
        ("pack", "pack_name"),
        ("version", "version"),
    ] {
        out[key] = json!(row.try_get::<String, _>(column)?);
    }
    out["tags"] = serde_json::from_str(&row.try_get::<String, _>("tags")?).unwrap_or(json!([]));
    out["assetKind"] = json!("preset");
    out["daw"] = json!("fl-studio");
    out["ready"] = json!(false);
    out["coverAssetId"] = Value::Null;
    out["size"] = json!(row.try_get::<i64, _>("bytes")?);
    out["cloudState"] = json!(if row.try_get::<String, _>("status")? == "published" {
        "available"
    } else {
        "removed"
    });
    Ok(out)
}
async fn listing(s: &AppState, q: PresetQuery, admin: bool) -> ApiResult<Value> {
    if q.text.len() > 512 {
        return Err(ApiError::bad("Search is too long"));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 1000);
    let offset = q.offset.unwrap_or(0).max(0);
    let search = format!("%{}%", q.text.to_lowercase());
    let preset_type = q.preset_type.unwrap_or_default();
    if !["", "mixer", "channel", "unknown"].contains(&preset_type.as_str()) {
        return Err(ApiError::bad("Invalid preset type"));
    }
    let type_search = if preset_type.is_empty() {
        "%".to_owned()
    } else {
        format!("%\"presetType\":\"{preset_type}\"%")
    };
    let pack = q.pack_id.unwrap_or_default();
    let rows=sqlx::query("SELECT p.*,k.title AS pack_name,e.payload AS metadata FROM presets p JOIN packs k ON k.id=p.pack_id LEFT JOIN asset_metadata_effective e ON e.asset_id=p.id WHERE ($1=1 OR (p.status='published' AND k.status='published')) AND ($2='' OR p.pack_id=$2) AND p.inspection LIKE $6 AND (LOWER(p.name) LIKE $3 OR LOWER(p.tags) LIKE $3) ORDER BY p.created_at DESC,p.id LIMIT $4 OFFSET $5")
        .bind(if admin {1i64}else{0}).bind(&pack).bind(&search).bind(limit).bind(offset).bind(&type_search).fetch_all(&s.db).await?;
    let total:i64=sqlx::query("SELECT count(*) AS n FROM presets p JOIN packs k ON k.id=p.pack_id WHERE ($1=1 OR (p.status='published' AND k.status='published')) AND ($2='' OR p.pack_id=$2) AND p.inspection LIKE $4 AND (LOWER(p.name) LIKE $3 OR LOWER(p.tags) LIKE $3)")
        .bind(if admin {1i64}else{0}).bind(pack).bind(search).bind(&type_search).fetch_one(&s.db).await?.try_get("n")?;
    let mut items = vec![];
    for row in &rows {
        let mut raw = preset_json(row)?;
        if let Some(value) = row
            .try_get::<Option<String>, _>("metadata")?
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        {
            for field in [
                "name",
                "tags",
                "categoryIds",
                "coverAssetId",
                "overriddenFields",
            ] {
                if let Some(v) = value.get(field) {
                    raw[field] = v.clone();
                }
            }
        }
        items.push(raw);
    }
    Ok(json!({"items":items,"total":total}))
}
pub async fn list(
    State(s): State<AppState>,
    _user: User,
    Query(q): Query<PresetQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(listing(&s, q, false).await?))
}
pub async fn admin_list(
    State(s): State<AppState>,
    _owner: crate::rbac::Staff<crate::rbac::perm::Read>,
    Query(q): Query<PresetQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(listing(&s, q, true).await?))
}

async fn source(s: &AppState, id: &str) -> Result<DriveFile> {
    let row=sqlx::query("SELECT a.root_id,a.file_id,a.payload,p.version FROM preset_sources a JOIN presets p ON p.id=a.preset_id JOIN packs k ON k.id=p.pack_id WHERE p.id=$1 AND p.status='published' AND k.status='published'").bind(id).fetch_optional(&s.db).await?.context("Preset is not available")?;
    let file: DriveFile = serde_json::from_str(&row.try_get::<String, _>("payload")?)?;
    let root_id: String = row.try_get("root_id")?;
    let (root, current, _) = s.sources.catalog.resource(&file.id)?;
    ensure!(
        root.enabled
            && root.id == root_id
            && content_version(&current) == row.try_get::<String, _>("version")?,
        "Preset source changed; synchronize the catalog"
    );
    Ok(file)
}
pub async fn inspect(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let file = source(&s, &id).await?;
    let size = file
        .size
        .parse::<u64>()
        .map_err(|_| ApiError::bad("Invalid preset size"))?;
    let remote = RemoteAudio::new(
        s.http.clone(),
        format!(
            "{}/files/{}?alt=media&supportsAllDrives=true",
            s.sources.api(),
            file.id
        ),
        s.sources.token(&s).await?,
        size,
    )?;
    let inspection = tokio::task::spawn_blocking(move || preset::inspect(&mut { remote }, size))
        .await
        .map_err(|_| ApiError::bad("Inspection failed"))??;
    let payload =
        serde_json::to_string(&inspection).map_err(|_| ApiError::bad("Inspection failed"))?;
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE presets SET inspection=$1 WHERE id=$2")
        .bind(&payload)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO audit_log(id,actor_id,action,target_id,before_json,after_json,reason,created_at) VALUES($1,$2,'preset.inspect',$3,'{}',$4,'Read-only FL Studio metadata inspection',$5)")
        .bind(uuid::Uuid::new_v4().to_string()).bind(owner.sub).bind(id).bind(payload).bind(chrono::Utc::now().timestamp_millis()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(serde_json::to_value(inspection).unwrap_or_default()))
}

pub(crate) async fn selected_file(s: &AppState, id: &str) -> Result<(PathBuf, String, u64)> {
    let file = source(s, id).await?;
    let latest: DriveFile = serde_json::from_value(
        s.sources
            .get(
                s,
                &format!("files/{}", file.id),
                &[
                    ("fields", crate::sources::FIELDS.into()),
                    ("supportsAllDrives", "true".into()),
                ],
            )
            .await?,
    )?;
    ensure!(
        !latest.trashed && content_version(&latest) == content_version(&file),
        "Preset changed on Drive; synchronize before downloading"
    );
    let _gate = s.sources.download.lock().await;
    let path = s.sources.raw_file(s, &file).await?;
    let copy = path.clone();
    let (hash, size) = tokio::task::spawn_blocking(move || {
        let mut f = std::fs::File::open(&copy)?;
        let size = f.metadata()?.len();
        let mut signature = [0; 4];
        f.read_exact(&mut signature)?;
        ensure!(&signature == b"FLhd", "Invalid FL Studio preset signature");
        Ok::<_, anyhow::Error>((hash_file(&copy)?, size))
    })
    .await??;
    sqlx::query("UPDATE presets SET sha256=$1,bytes=$2 WHERE id=$3")
        .bind(&hash)
        .bind(size as i64)
        .bind(id)
        .execute(&s.db)
        .await?;
    Ok((path, hash, size))
}
fn sign(id: &str, expires: i64) -> String {
    static KEY: OnceLock<String> = OnceLock::new();
    let key = KEY.get_or_init(|| format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()));
    let mut h = Hmac::<Sha256>::new_from_slice(key.as_bytes()).unwrap();
    h.update(format!("preset|{id}|{expires}").as_bytes());
    hex::encode(h.finalize().into_bytes())
}
pub async fn download(
    State(s): State<AppState>,
    User(user): User,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    crate::admin_modules::require_cloud_available(&s).await?;
    let status: String = sqlx::query("SELECT status FROM users WHERE id=$1")
        .bind(user.sub)
        .fetch_one(&s.db)
        .await?
        .try_get("status")?;
    if status != "active" {
        return Err(ApiError::forbidden());
    }
    let (_, hash, size) = selected_file(&s, &id).await?;
    let row=sqlx::query("SELECT p.*,k.title AS pack_name FROM presets p JOIN packs k ON k.id=p.pack_id WHERE p.id=$1").bind(&id).fetch_one(&s.db).await?;
    let expires = chrono::Utc::now().timestamp() + 180;
    Ok(Json(
        json!({"preset":preset_json(&row)?,"url":format!("{}/v1/preset-media/{id}?expires={expires}&signature={}",s.config.public_api_url,sign(&id,expires)),"sha256":hash,"bytes":size,"expiresIn":180}),
    ))
}
#[derive(Deserialize)]
pub struct MediaQuery {
    pub expires: i64,
    pub signature: String,
}
pub async fn media(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<MediaQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    use subtle::ConstantTimeEq;
    let now = chrono::Utc::now().timestamp();
    let expected = hex::decode(sign(&id, q.expires)).unwrap_or_default();
    let provided = hex::decode(q.signature).unwrap_or_default();
    if q.expires < now
        || q.expires > now + 600
        || expected.len() != provided.len()
        || expected.ct_eq(&provided).unwrap_u8() != 1
    {
        return Err(ApiError::forbidden());
    }
    let (path, _, size) = selected_file(&s, &id).await?;
    let lease = s.sources.lease(&path);
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| ApiError::not_found())?;
    let start = headers
        .get(header::RANGE)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("bytes="))
        .and_then(|h| h.strip_suffix('-'))
        .and_then(|h| h.parse::<u64>().ok())
        .unwrap_or(0);
    if start >= size {
        return Ok(StatusCode::RANGE_NOT_SATISFIABLE.into_response());
    }
    file.seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(|_| ApiError::not_found())?;
    let mut response = Response::builder()
        .status(if start > 0 {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, size - start)
        .header(header::CACHE_CONTROL, "private, no-store")
        .header(header::ACCEPT_RANGES, "bytes");
    if start > 0 {
        response = response.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{size}", size - 1),
        );
    }
    use futures_util::StreamExt;
    response
        .body(Body::from_stream(
            tokio_util::io::ReaderStream::new(file.take(size - start)).map(move |chunk| {
                let _keep = &lease;
                chunk
            }),
        ))
        .map_err(|e| ApiError::bad(e.to_string()))
}

pub fn start(s: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if s.sources.publication_pending() || !crate::sources::Sources::configured(&s) {
                continue;
            }
            let result=async{let row=sqlx::query("SELECT id FROM presets WHERE status='published' AND inspection LIKE '%uninspected%' ORDER BY created_at LIMIT 1").fetch_optional(&s.db).await?;if let Some(row)=row{let id:String=row.try_get("id")?;let file=source(&s,&id).await?;let remote=RemoteAudio::new(s.http.clone(),format!("{}/files/{}?alt=media",s.sources.api(),file.id),s.sources.token(&s).await?,file.size.parse()?)?;let size=file.size.parse::<u64>()?;let result=tokio::task::spawn_blocking(move||preset::inspect(&mut {remote},size)).await??;sqlx::query("UPDATE presets SET inspection=$1 WHERE id=$2").bind(serde_json::to_string(&result)?).bind(id).execute(&s.db).await?;}Ok::<_,anyhow::Error>(())}.await;
            if let Err(e) = result {
                tracing::warn!(error=%e,"Preset inspection deferred");
            }
        }
    });
}
