//! ZIP64 manifests and bounded Drive-to-Drive delivery. No archive is written to disk.
use crate::{
    error::{ApiError, ApiResult},
    remote_audio::RemoteAudio,
    AppState,
};
use anyhow::{ensure, Context, Result};
use axum::{
    extract::{Path, State},
    Json,
};
use r9_cloud_library::cloud::{content_version, DriveFile, WatchRoot};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{
    io::{Read, Seek, SeekFrom},
    time::Duration,
};
const CHUNK: usize = 8 * 1024 * 1024;
const MAX_EXPANDED: u64 = 200 * 1024 * 1024 * 1024;
use r9_cloud_library::archive::ArchiveEntry as Entry;
pub async fn migrate(s: &AppState) -> Result<()> {
    sqlx::raw_sql(include_str!("../migrations/004_drive_jobs.sql"))
        .execute(&s.db)
        .await?;
    Ok(())
}
pub fn validate_mode(mode: &str) -> Result<&str> {
    ensure!(
        ["off", "index", "extract-drive"].contains(&mode),
        "Choose off, index or extract-drive"
    );
    Ok(mode)
}
pub async fn zip_mode(s: &AppState, root: &WatchRoot) -> Result<String> {
    Ok(
        sqlx::query("SELECT zip_mode FROM drive_root_options WHERE root_id=$1")
            .bind(&root.id)
            .fetch_optional(&s.db)
            .await?
            .and_then(|r| r.try_get("zip_mode").ok())
            .unwrap_or_else(|| if root.auto_zip { "index" } else { "off" }.into()),
    )
}
pub async fn set_zip_mode(s: &AppState, id: &str, mode: &str) -> Result<()> {
    validate_mode(mode)?;
    sqlx::query("INSERT INTO drive_root_options(root_id,zip_mode) VALUES($1,$2) ON CONFLICT(root_id) DO UPDATE SET zip_mode=excluded.zip_mode").bind(id).bind(mode).execute(&s.db).await?;
    if mode != "extract-drive" {
        sqlx::query("UPDATE drive_archive_jobs SET state='paused',updated_at=$1 WHERE root_id=$2 AND state IN ('queued','running','retry')").bind(crate::routes::now()).bind(id).execute(&s.db).await?;
    }
    Ok(())
}
pub async fn enqueue(s: &AppState, root: &WatchRoot, file: &DriveFile) -> Result<()> {
    let size = file.size.parse::<u64>()?;
    ensure!(
        size > 0 && size <= 50 * 1024 * 1024 * 1024,
        "ZIP exceeds 50 GB"
    );
    let version = content_version(file);
    let id = hex::encode(Sha256::digest(format!(
        "extract:{}:{}:{version}",
        root.id, file.id
    )));
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE drive_archive_jobs SET state='paused',error='A newer archive version is available',updated_at=$1 WHERE root_id=$2 AND zip_file_id=$3 AND version!=$4 AND state IN ('queued','running','retry')").bind(crate::routes::now()).bind(&root.id).bind(&file.id).bind(&version).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO drive_archive_jobs(id,root_id,zip_file_id,version,name,payload,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$7,$7) ON CONFLICT(root_id,zip_file_id,version) DO NOTHING").bind(&id).bind(&root.id).bind(&file.id).bind(version).bind(&file.name).bind(serde_json::to_string(file)?).bind(crate::routes::now()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
pub async fn managed_file(s: &AppState, id: &str) -> Result<bool> {
    Ok(sqlx::query("SELECT drive_file_id FROM drive_archive_entries WHERE drive_file_id=$1 UNION ALL SELECT drive_id FROM drive_extract_folders WHERE drive_id=$1 AND logical_key NOT LIKE 'pack-v4:%' AND logical_key!='pack-root-v4' LIMIT 1").bind(id).fetch_optional(&s.db).await?.is_some())
}
pub async fn origin(s: &AppState, id: &str) -> Result<Option<Value>> {
    let row=sqlx::query("SELECT j.root_id,j.zip_file_id,j.version,e.path,e.state FROM drive_archive_entries e JOIN drive_archive_jobs j ON j.id=e.job_id WHERE e.drive_file_id=$1 AND e.state='verified'").bind(id).fetch_optional(&s.db).await?;
    let Some(r) = row else { return Ok(None) };
    let root: String = r.try_get("root_id")?;
    let zip: String = r.try_get("zip_file_id")?;
    let path: String = r.try_get("path")?;
    let version: String = r.try_get("version")?;
    let parsed = s
        .sources
        .catalog
        .library
        .get_value(&format!("zip-layout-v4:{root}:{zip}:{version}"))?
        .and_then(|v| serde_json::from_str::<r9_cloud_library::pack_layout::Layout>(&v).ok());
    let normalized_path = parsed.as_ref().map(|l| l.normalized_path(&path).to_owned());
    let group = parsed.and_then(|l| l.group(&path).cloned());
    Ok(Some(
        json!({"rootId":root,"zipFileId":zip,"version":version,"entryPath":path,"normalizedEntryPath":normalized_path,"packFolder":group,"logicalKey":format!("zip:{root}:{zip}:{path}"),"verified":true}),
    ))
}
pub async fn list(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let mut modes=std::collections::HashMap::new();let mut enabled=std::collections::HashSet::new();
    for root in s.sources.catalog.roots()? {modes.insert(root.id.clone(),zip_mode(&s,&root).await?);if root.enabled{enabled.insert(root.id);}}
    let rows=sqlx::query("SELECT id,root_id,name,state,phase,total_entries,completed_entries,total_bytes,uploaded_bytes,error,updated_at FROM drive_archive_jobs ORDER BY created_at DESC LIMIT 200").fetch_all(&s.db).await?;
    Ok(Json(
        json!({"jobs":rows.into_iter().map(|r|json!({"zipMode":modes.get(&r.get::<String,_>("root_id")).map(String::as_str).unwrap_or("off"),"active":enabled.contains(&r.get::<String,_>("root_id")) && modes.get(&r.get::<String,_>("root_id")).is_some_and(|m|m=="extract-drive"),"id":r.try_get::<String,_>("id").unwrap_or_default(),"rootId":r.try_get::<String,_>("root_id").unwrap_or_default(),"name":r.try_get::<String,_>("name").unwrap_or_default(),"state":r.try_get::<String,_>("state").unwrap_or_default(),"phase":r.try_get::<String,_>("phase").unwrap_or_default(),"totalEntries":r.try_get::<i64,_>("total_entries").unwrap_or(0),"completedEntries":r.try_get::<i64,_>("completed_entries").unwrap_or(0),"totalBytes":r.try_get::<i64,_>("total_bytes").unwrap_or(0),"uploadedBytes":r.try_get::<i64,_>("uploaded_bytes").unwrap_or(0),"error":r.try_get::<String,_>("error").unwrap_or_default(),"updatedAt":r.try_get::<i64,_>("updated_at").unwrap_or(0)})).collect::<Vec<_>>()}),
    ))
}
pub async fn action(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::JobsManage>,
    Path((id, action)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    if !["pause", "resume", "retry"].contains(&action.as_str()) {
        return Err(ApiError::bad("Unknown archive action"));
    }
    let row = sqlx::query("SELECT root_id,state FROM drive_archive_jobs WHERE id=$1")
        .bind(&id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let old: String = row.try_get("state")?;
    if old == "complete" {
        return Err(ApiError::bad("Archive is already complete"));
    }
    let state = if action == "pause" {
        "paused"
    } else {
        "queued"
    };
    let root = s
        .sources
        .catalog
        .roots()?
        .into_iter()
        .find(|r| r.id == row.try_get::<String, _>("root_id").unwrap_or_default())
        .ok_or_else(ApiError::not_found)?;
    if action != "pause" && (!root.enabled || zip_mode(&s, &root).await? != "extract-drive") {
        return Err(ApiError::bad("Enable extract-drive on this source first"));
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE drive_archive_jobs SET state=$1,error='',attempts=0,next_attempt=0,updated_at=$2 WHERE id=$3").bind(state).bind(crate::routes::now()).bind(&id).execute(&mut *tx).await?;
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        &format!("archive.{action}"),
        &id,
        json!({"state":old}),
        json!({"state":state}),
        "Owner changed extraction queue",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"state":state})))
}
#[cfg(test)]
use r9_cloud_library::archive::central_bounds;
#[cfg(test)]
fn safe_path(path: &str) -> bool {
    r9_cloud_library::archive::safe_member_path(path)
        && !r9_cloud_library::archive::ignored_member(path)
}
pub(crate) fn pack_node_id(root: &str, zip: &str, folder: &str) -> String {
    hex::encode(Sha256::digest(if folder.is_empty() {
        format!("zip-folder:{root}:{zip}")
    } else {
        format!("zip-pack:{root}:{zip}:{folder}")
    }))
}
fn layout(
    s: &AppState,
    root: &WatchRoot,
    zip: &DriveFile,
) -> Result<r9_cloud_library::pack_layout::Layout> {
    let key = format!(
        "zip-layout-v4:{}:{}:{}",
        root.id,
        zip.id,
        content_version(zip)
    );
    s.sources
        .catalog
        .library
        .get_value(&key)?
        .map(|v| serde_json::from_str(&v).map_err(Into::into))
        .unwrap_or_else(|| Ok(Default::default()))
}
fn manifest<R: Read + Seek>(reader: R, size: u64) -> Result<Vec<Entry>> {
    r9_cloud_library::archive::directory(reader, size, MAX_EXPANDED)
}
async fn active(s: &AppState, job: &str, root: &WatchRoot) -> Result<()> {
    let state: String = sqlx::query("SELECT state FROM drive_archive_jobs WHERE id=$1")
        .bind(job)
        .fetch_one(&s.db)
        .await?
        .try_get("state")?;
    ensure!(state == "running", "Archive paused");
    let current = s
        .sources
        .catalog
        .roots()?
        .into_iter()
        .find(|r| r.id == root.id)
        .context("Source was removed")?;
    ensure!(
        current.enabled && zip_mode(s, &current).await? == "extract-drive",
        "Source extraction is paused"
    );
    Ok(())
}
pub(crate) async fn drive_id(s: &AppState) -> Result<String> {
    let data = s
        .sources
        .get(
            s,
            "files/generateIds",
            &[("count", "1".into()), ("space", "drive".into())],
        )
        .await?;
    Ok(data["ids"][0]
        .as_str()
        .context("Drive did not return a file ID")?
        .into())
}
pub(crate) async fn folder(s: &AppState, key: &str, parent: &str, name: &str) -> Result<String> {
    let row = sqlx::query("SELECT drive_id FROM drive_extract_folders WHERE logical_key=$1")
        .bind(key)
        .fetch_optional(&s.db)
        .await?;
    let id = if let Some(row) = row {
        row.try_get("drive_id")?
    } else {
        let id = drive_id(s).await?;
        sqlx::query("INSERT INTO drive_extract_folders(logical_key,drive_id,parent_id,name) VALUES($1,$2,$3,$4) ON CONFLICT(logical_key) DO NOTHING").bind(key).bind(&id).bind(parent).bind(name).execute(&s.db).await?;
        sqlx::query("SELECT drive_id FROM drive_extract_folders WHERE logical_key=$1")
            .bind(key)
            .fetch_one(&s.db)
            .await?
            .try_get("drive_id")?
    };
    let response = s
        .http
        .get(format!("{}/files/{id}", s.sources.api()))
        .query(&[("fields", "id,mimeType,parents,appProperties,trashed")])
        .bearer_auth(s.sources.token(s).await?)
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        let mut value = json!({"id":id,"name":name,"mimeType":"application/vnd.google-apps.folder","appProperties":{"r9cloud":"extract","logical":key}});
        if !parent.is_empty() {
            value["parents"] = json!([parent]);
        }
        let response = s
            .http
            .post(format!("{}/files", s.sources.api()))
            .bearer_auth(s.sources.token(s).await?)
            .json(&value)
            .send()
            .await?;
        if !response.status().is_success() {
            ensure!(
                response.status() == reqwest::StatusCode::CONFLICT,
                "Could not create extraction folder"
            );
        }
        // Verify ownership and location even after a conflicting retry.
        let value = s
            .sources
            .get(
                s,
                &format!("files/{id}"),
                &[("fields", "id,mimeType,parents,appProperties,trashed".into())],
            )
            .await?;
        validate_folder(&value, parent, key)?;
    } else {
        validate_folder(
            &response.error_for_status()?.json::<Value>().await?,
            parent,
            key,
        )?;
    }
    Ok(id)
}
/// What made a Drive file: "extract" or "sampledrive". Files made before the
/// R9 CLOUD rename carry the mark under the old key.
pub(crate) fn app_mark(v: &Value) -> Option<&str> {
    v["appProperties"]["r9cloud"].as_str().or_else(|| v["appProperties"]["samplevault"].as_str())
}
fn validate_folder(v: &Value, parent: &str, key: &str) -> Result<()> {
    ensure!(
        v["mimeType"] == "application/vnd.google-apps.folder"
            && v["trashed"] != true
            && app_mark(v) == Some("extract")
            && v["appProperties"]["logical"].as_str() == Some(key),
        "Extraction folder is not app-owned"
    );
    if !parent.is_empty() {
        ensure!(
            v["parents"]
                .as_array()
                .is_some_and(|p| p.iter().any(|v| v.as_str() == Some(parent))),
            "Extraction folder moved outside allowed scope"
        );
    }
    Ok(())
}
type FolderCache = tokio::sync::Mutex<std::collections::HashMap<String, String>>;
async fn output_parent(
    s: &AppState,
    job: &str,
    entry: &Entry,
    folders: &FolderCache,
) -> Result<String> {
    let _ = folders;
    let name: String = sqlx::query("SELECT name FROM drive_archive_jobs WHERE id=$1")
        .bind(job)
        .fetch_one(&s.db)
        .await?
        .get("name");
    let paths = sqlx::query("SELECT path FROM drive_archive_entries WHERE job_id=$1")
        .bind(job)
        .fetch_all(&s.db)
        .await?
        .iter()
        .map(|r| r.get::<String, _>("path"))
        .collect::<Vec<_>>();
    let layout =
        r9_cloud_library::pack_layout::Layout::detect(&name, paths.iter().map(String::as_str));
    let title = layout.pack_title(&name, &entry.path);
    let (_, parent, _) =
        crate::pack_registry::destination(s, &title, layout.normalized_path(&entry.path)).await?;

    Ok(parent)
}
pub(crate) fn upload_url(_s: &AppState, value: &str) -> Result<url::Url> {
    let url = url::Url::parse(value)?;
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "Invalid upload session"
    );
    #[cfg(test)]
    if url.origin() == url::Url::parse(&_s.sources.api())?.origin() {
        return Ok(url);
    }
    ensure!(
        url.scheme() == "https"
            && url.host_str() == Some("www.googleapis.com")
            && url.path().starts_with("/upload/drive/v3/files"),
        "Upload session escaped Drive"
    );
    Ok(url)
}
pub(crate) fn acknowledged(response: &reqwest::Response, size: u64) -> Result<u64> {
    let value = response
        .headers()
        .get("range")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("");
    if value.is_empty() {
        return Ok(0);
    }
    let end = value
        .strip_prefix("bytes=0-")
        .context("Invalid upload acknowledgment")?
        .parse::<u64>()?;
    ensure!(end < size, "Invalid upload offset");
    Ok(end + 1)
}
async fn upload_entry(
    s: &AppState,
    root: &WatchRoot,
    job: &str,
    file: &DriveFile,
    entry: Entry,
    folders: &FolderCache,
) -> Result<()> {
    active(s, job, root).await?;
    let row=sqlx::query("SELECT drive_file_id,upload_session,uploaded_bytes FROM drive_archive_entries WHERE job_id=$1 AND entry_index=$2").bind(job).bind(entry.index).fetch_one(&s.db).await?;
    let mut id: String = row.try_get("drive_file_id")?;
    if id.is_empty() {
        id = drive_id(s).await?;
        sqlx::query(
            "UPDATE drive_archive_entries SET drive_file_id=$1 WHERE job_id=$2 AND entry_index=$3",
        )
        .bind(&id)
        .bind(job)
        .bind(entry.index)
        .execute(&s.db)
        .await?;
    }
    let parent = output_parent(s, job, &entry, folders).await?;
    let existing = s
        .http
        .get(format!("{}/files/{id}", s.sources.api()))
        .query(&[(
            "fields",
            "id,size,sha256Checksum,parents,appProperties,trashed",
        )])
        .bearer_auth(s.sources.token(s).await?)
        .send()
        .await?;
    let mut existing = if existing.status().is_success() {
        Some(existing.json::<Value>().await?)
    } else {
        ensure!(
            existing.status() == reqwest::StatusCode::NOT_FOUND,
            "Could not check extraction output"
        );
        None
    };
    let mut session = row.try_get::<String, _>("upload_session")?;
    let mut offset = 0u64;
    if existing.is_none() && !session.is_empty() {
        let sealed = crate::connections::unseal(&s.config, &session)?;
        let response = s
            .http
            .put(upload_url(s, &sealed)?)
            .header("Content-Length", 0)
            .header("Content-Range", format!("bytes */{}", entry.bytes))
            .bearer_auth(s.sources.token(s).await?)
            .send()
            .await?;
        if response.status().as_u16() == 308 {
            offset = acknowledged(&response, entry.bytes)?;
            session = sealed;
        } else if response.status() == reqwest::StatusCode::NOT_FOUND {
            session.clear();
        } else if response.status().is_success() {
            existing = Some(response.json::<Value>().await?);
            session.clear();
        } else {
            anyhow::bail!("Could not resume upload");
        }
    }
    if existing.is_none() && session.is_empty() {
        let api = s.sources.api();
        let base = if api == "https://www.googleapis.com/drive/v3" {
            "https://www.googleapis.com/upload/drive/v3".into()
        } else {
            format!("{api}/upload")
        };
        let response=s.http.post(format!("{base}/files")).query(&[("uploadType","resumable"),("fields",crate::sources::FIELDS)]).header("X-Upload-Content-Type","application/octet-stream").header("X-Upload-Content-Length",entry.bytes).bearer_auth(s.sources.token(s).await?).json(&json!({"id":id,"name":entry.path.rsplit('/').next().unwrap_or("asset"),"parents":[parent],"appProperties":{"r9cloud":"extract","job":job,"entry":entry.index.to_string()}})).send().await?.error_for_status()?;
        session = response
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .context("Drive did not provide upload session")?
            .into();
        upload_url(s, &session)?;
        sqlx::query("UPDATE drive_archive_entries SET upload_session=$1,uploaded_bytes=0,state='uploading' WHERE job_id=$2 AND entry_index=$3").bind(crate::connections::seal(&s.config,&session)?).bind(job).bind(entry.index).execute(&s.db).await?;
    }
    // Read the entry from the beginning on resume so CRC/SHA cover the entire original.
    // Only a pair of 8 MB chunks can queue between decompressor and uploader.
    let mut source = RemoteAudio::archive(s, file)?;
    let input = entry.clone();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(2);
    let (done_tx, done_rx) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        let result = (|| -> Result<String> {
            let size = r9_cloud_library::audio::MediaSource::byte_len(&source).unwrap_or(0);
            let start = r9_cloud_library::archive::data_start(&mut source, &input, size)?;
            source.seek(SeekFrom::Start(start))?;
            let compressed = source.take(input.compressed);
            let mut decoder: Box<dyn Read> = if input.method == 0 {
                Box::new(compressed)
            } else {
                Box::new(flate2::read::DeflateDecoder::new(compressed))
            };
            let mut hash = Sha256::new();
            let mut crc = crc32fast::Hasher::new();
            let mut read = 0u64;
            loop {
                let mut chunk = vec![0; CHUNK];
                let mut n = 0;
                while n < CHUNK {
                    let got = decoder.read(&mut chunk[n..])?;
                    if got == 0 {
                        break;
                    }
                    n += got;
                }
                if n == 0 {
                    break;
                }
                chunk.truncate(n);
                read += n as u64;
                ensure!(read <= input.bytes, "Entry exceeded declared size");
                hash.update(&chunk);
                crc.update(&chunk);
                tx.blocking_send(chunk)
                    .map_err(|_| anyhow::anyhow!("Extraction paused"))?;
            }
            ensure!(
                read == input.bytes && crc.finalize() == input.crc,
                "ZIP CRC/length verification failed"
            );
            Ok(hex::encode(hash.finalize()))
        })();
        let _ = done_tx.send(result);
    });
    let mut position = 0u64;
    while let Some(chunk) = rx.recv().await {
        active(s, job, root).await?;
        let end = position + chunk.len() as u64;
        if existing.is_none() && end > offset {
            let start = offset.max(position);
            let body = chunk[(start - position) as usize..].to_vec();
            let response = s
                .http
                .put(upload_url(s, &session)?)
                .header("Content-Length", body.len())
                .header(
                    "Content-Range",
                    format!("bytes {start}-{}/{}", end - 1, entry.bytes),
                )
                .bearer_auth(s.sources.token(s).await?)
                .body(body)
                .send()
                .await?;
            if response.status().as_u16() == 308 {
                let ack = acknowledged(&response, entry.bytes)?;
                ensure!(ack == end, "Drive acknowledged an unexpected offset");
                offset = ack;
            } else {
                response.error_for_status()?;
                ensure!(end == entry.bytes, "Drive completed upload early");
                offset = end;
            }
            sqlx::query("UPDATE drive_archive_entries SET uploaded_bytes=$1 WHERE job_id=$2 AND entry_index=$3").bind(offset as i64).bind(job).bind(entry.index).execute(&s.db).await?;
            sqlx::query("UPDATE drive_archive_jobs SET uploaded_bytes=(SELECT COALESCE(SUM(uploaded_bytes),0) FROM drive_archive_entries WHERE job_id=$1),updated_at=$2 WHERE id=$1").bind(job).bind(crate::routes::now()).execute(&s.db).await?;
        }
        position = end;
    }
    let hash = done_rx.await.context("ZIP reader stopped")??;
    // A zero byte resource still requires a final empty resumable request.
    if entry.bytes == 0 && existing.is_none() {
        s.http
            .put(upload_url(s, &session)?)
            .header("Content-Length", 0)
            .header("Content-Range", "bytes */0")
            .bearer_auth(s.sources.token(s).await?)
            .send()
            .await?
            .error_for_status()?;
    }
    let verified=s.sources.get(s,&format!("files/{id}"),&[("fields","id,name,mimeType,parents,version,size,sha256Checksum,md5Checksum,modifiedTime,trashed,appProperties".into())]).await?;
    ensure!(
        verified["trashed"] != true
            && verified["size"]
                .as_str()
                .and_then(|v| v.parse::<u64>().ok())
                == Some(entry.bytes)
            && verified["parents"]
                .as_array()
                .is_some_and(|p| p.iter().any(|v| v.as_str() == Some(parent.as_str())))
            && verified["appProperties"]["job"].as_str() == Some(job),
        "Extraction output identity mismatch"
    );
    ensure!(
        verified["sha256Checksum"].as_str() == Some(hash.as_str()),
        "Drive SHA256 verification failed; output is not published"
    );
    let current: DriveFile = serde_json::from_value(
        s.sources
            .get(
                s,
                &format!("files/{}", file.id),
                &[("fields", crate::sources::FIELDS.into())],
            )
            .await?,
    )?;
    ensure!(
        !current.trashed && content_version(&current) == content_version(file),
        "Archive changed during transfer; output is not published"
    );
    sqlx::query("UPDATE drive_archive_entries SET state='verified',sha256=$1,payload=$2,upload_session='',uploaded_bytes=bytes WHERE job_id=$3 AND entry_index=$4").bind(hash).bind(verified.to_string()).bind(job).bind(entry.index).execute(&s.db).await?;
    sqlx::query("UPDATE drive_archive_jobs SET completed_entries=(SELECT COUNT(*) FROM drive_archive_entries WHERE job_id=$1 AND state='verified'),updated_at=$2 WHERE id=$1").bind(job).bind(crate::routes::now()).execute(&s.db).await?;
    publish(
        s,
        root,
        job,
        file,
        &entry.path,
        serde_json::from_value(verified)?,
        "incremental",
    )
    .await?;
    Ok(())
}
async fn ensure_layout(s: &AppState, root: &WatchRoot, zip: &DriveFile, job: &str) -> Result<()> {
    if !layout(s, root, zip)?.folders.is_empty() {
        return Ok(());
    }
    let rows = sqlx::query("SELECT path FROM drive_archive_entries WHERE job_id=$1")
        .bind(job)
        .fetch_all(&s.db)
        .await?;
    let paths = rows
        .iter()
        .map(|r| r.get::<String, _>("path"))
        .collect::<Vec<_>>();
    let title = std::path::Path::new(&zip.name)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let value =
        r9_cloud_library::pack_layout::Layout::detect(&title, paths.iter().map(String::as_str));
    s.sources.catalog.library.set_value(
        &format!(
            "zip-layout-v4:{}:{}:{}",
            root.id,
            zip.id,
            content_version(zip)
        ),
        &serde_json::to_string(&value)?,
    )?;
    Ok(())
}
async fn publish(
    s: &AppState,
    root: &WatchRoot,
    _job: &str,
    zip: &DriveFile,
    path: &str,
    mut file: DriveFile,
    generation: &str,
) -> Result<()> {
    ensure_layout(s, root, zip, _job).await?;
    let detected = layout(s, root, zip)?;
    let fallback = r9_cloud_library::pack_layout::PackFolder {
        folder: String::new(),
        name: std::path::Path::new(&zip.name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        basis: "legacy-archive".into(),
        needs_review: true,
    };
    let group = detected.group(path).unwrap_or(&fallback);
    let normalized = detected.normalized_path(path);
    let group_node = pack_node_id(&root.id, &zip.id, &group.folder);
    let folder = DriveFile {
        id: group_node.clone(),
        name: group.name.clone(),
        mime_type: "application/vnd.google-apps.folder".into(),
        parents: vec![root.id.clone()],
        version: "1".into(),
        ..Default::default()
    };
    s.sources.catalog.upsert(root, &folder, generation)?;
    crate::metadata::folder_category(s, root, &folder).await?;
    let relative = if group.folder.is_empty() {
        normalized
    } else {
        normalized
            .strip_prefix(&format!("{}/", group.folder))
            .context("Pack folder boundary mismatch")?
    };
    let mut parent = group_node;
    let mut prefix = String::new();
    let parts = relative.split('/').collect::<Vec<_>>();
    for component in parts.iter().take(parts.len() - 1) {
        if !prefix.is_empty() {
            prefix.push('/')
        }
        prefix.push_str(component);
        let id = hex::encode(Sha256::digest(format!(
            "zip-folder:{}:{}:{}:{prefix}",
            root.id, zip.id, group.folder
        )));
        let directory = DriveFile {
            id: id.clone(),
            name: (*component).into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            parents: vec![parent],
            version: "1".into(),
            ..Default::default()
        };
        s.sources.catalog.upsert(root, &directory, generation)?;
        crate::metadata::folder_category(s, root, &directory).await?;
        parent = id;
    }
    file.parents = vec![parent];
    let fresh = s.sources.catalog.upsert(root, &file, generation)?;
    if r9_cloud_library::audio::validate_audio_extension(std::path::Path::new(&file.name))
        .is_ok()
    {
        s.sources.publish_file(s, root, &file, fresh).await?;
    } else if file.name.to_lowercase().ends_with(".fst") {
        crate::presets::discover(s, root, &file, fresh).await?;
    } else if crate::covers::image_file(&file.name) {
        crate::covers::discover(s, root, &file).await?;
    }
    Ok(())
}
pub async fn refresh_catalog(s: &AppState, root: &WatchRoot, generation: &str) -> Result<()> {
    if zip_mode(s,root).await? != "extract-drive" {return Ok(());}
    let rows=sqlx::query("SELECT j.id,j.zip_file_id,j.version,j.payload AS zip_payload,e.path,e.payload FROM drive_archive_jobs j JOIN drive_archive_entries e ON e.job_id=j.id WHERE j.root_id=$1 AND e.state='verified' ORDER BY j.created_at,e.entry_index").bind(&root.id).fetch_all(&s.db).await?;
    for row in rows {
        let zip_id: String = row.try_get("zip_file_id")?;
        let Ok((_, current, _)) = s.sources.catalog.resource(&zip_id) else {
            continue;
        };
        if content_version(&current) != row.try_get::<String, _>("version")? {
            continue;
        }
        let zip: DriveFile = serde_json::from_str(&row.try_get::<String, _>("zip_payload")?)?;
        let file: DriveFile = serde_json::from_str(&row.try_get::<String, _>("payload")?)?;
        publish(
            s,
            root,
            &row.try_get::<String, _>("id")?,
            &zip,
            &row.try_get::<String, _>("path")?,
            file,
            generation,
        )
        .await?;
    }
    Ok(())
}
pub(crate) async fn run(s: &AppState, job: &str) -> Result<()> {
    let row = sqlx::query("SELECT * FROM drive_archive_jobs WHERE id=$1")
        .bind(job)
        .fetch_one(&s.db)
        .await?;
    let root = s
        .sources
        .catalog
        .roots()?
        .into_iter()
        .find(|r| r.id == row.try_get::<String, _>("root_id").unwrap_or_default())
        .context("Source was removed")?;
    active(s, job, &root).await?;
    let file: DriveFile = serde_json::from_str(&row.try_get::<String, _>("payload")?)?;
    let (_, current, _) = s.sources.catalog.resource(&file.id)?;
    ensure!(
        content_version(&current) == content_version(&file),
        "Archive source changed"
    );
    let latest: DriveFile = serde_json::from_value(
        s.sources
            .get(
                s,
                &format!("files/{}", file.id),
                &[("fields", crate::sources::FIELDS.into())],
            )
            .await?,
    )?;
    ensure!(
        !latest.trashed && content_version(&latest) == content_version(&file),
        "Archive changed on Drive; synchronize first"
    );
    if row.try_get::<String, _>("phase")? == "inspect" {
        let remote = RemoteAudio::archive(s, &file)?.for_index(s, &file);
        let size = file.size.parse::<u64>()?;
        let entries = tokio::task::spawn_blocking(move || manifest(remote, size)).await??;
        let title = std::path::Path::new(&file.name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let layout = r9_cloud_library::pack_layout::Layout::detect(
            &title,
            entries.iter().map(|e| e.path.as_str()),
        );
        s.sources.catalog.library.set_value(
            &format!(
                "zip-layout-v4:{}:{}:{}",
                root.id,
                file.id,
                content_version(&file)
            ),
            &serde_json::to_string(&layout)?,
        )?;
        let total = entries.iter().map(|e| e.bytes).sum::<u64>();
        let mut tx = s.db.begin().await?;
        for entry in &entries {
            sqlx::query("INSERT INTO drive_archive_entries(job_id,entry_index,path,bytes,crc32,compressed_bytes,payload) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(job_id,entry_index) DO NOTHING").bind(job).bind(entry.index).bind(&entry.path).bind(entry.bytes as i64).bind(entry.crc as i64).bind(entry.compressed as i64).bind(serde_json::to_string(entry)?).execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE drive_archive_jobs SET phase='upload',total_entries=$1,total_bytes=$2,updated_at=$3 WHERE id=$4").bind(entries.len() as i64).bind(total as i64).bind(crate::routes::now()).bind(job).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    let folders = FolderCache::default();
    loop {
        active(s, job, &root).await?;
        let rows=sqlx::query("SELECT payload FROM drive_archive_entries WHERE job_id=$1 AND state!='verified' ORDER BY entry_index LIMIT 2").bind(job).fetch_all(&s.db).await?;
        if rows.is_empty() {
            break;
        }
        let mut entries = Vec::new();
        for row in rows {
            entries.push(serde_json::from_str::<Entry>(
                &row.try_get::<String, _>("payload")?,
            )?);
        }
        // Two bounded streams overlap network latency. Await both before retrying a failed job.
        let results = futures_util::future::join_all(
            entries
                .into_iter()
                .map(|entry| upload_entry(s, &root, job, &file, entry, &folders)),
        )
        .await;
        for result in results {
            result?;
        }
    }
    sqlx::query("UPDATE drive_archive_jobs SET state='complete',phase='complete',error='',updated_at=$1 WHERE id=$2 AND state='running'").bind(crate::routes::now()).bind(job).execute(&s.db).await?;
    s.sources.catalog.notify(
        "Archive ready",
        &format!("{} · extracted to Drive", file.name),
        &root.id,
        &file.name,
    )?;
    Ok(())
}
pub fn start(s: AppState) {
    tokio::spawn(async move {
        // This v1 uses one backend worker. Reopening the backend recovers interrupted manifests.
        let _ = sqlx::query("UPDATE drive_archive_jobs SET state='queued' WHERE state='running'")
            .execute(&s.db)
            .await;
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if !crate::sources::Sources::configured(&s) {
                continue;
            }
            let result=async {
            let row=sqlx::query("SELECT id,attempts FROM drive_archive_jobs WHERE state IN ('queued','retry') AND next_attempt<=$1 ORDER BY created_at LIMIT 1").bind(crate::routes::now()).fetch_optional(&s.db).await?;let Some(row)=row else{return Ok::<_,anyhow::Error>(())};let id:String=row.try_get("id")?;let attempts:i64=row.try_get("attempts")?;
            if sqlx::query("UPDATE drive_archive_jobs SET state='running',updated_at=$1 WHERE id=$2 AND state IN ('queued','retry')").bind(crate::routes::now()).bind(&id).execute(&s.db).await?.rows_affected()==0{return Ok(())}
            if let Err(e)=run(&s,&id).await {let error=e.to_string();tracing::warn!(job=%id,error=%error,"Archive extraction deferred");sqlx::query("UPDATE drive_archive_jobs SET state=$1,error=$2,attempts=attempts+1,next_attempt=$3,updated_at=$4 WHERE id=$5 AND state='running'").bind(if attempts>=7{"failed"}else{"retry"}).bind(error.chars().take(500).collect::<String>()).bind(crate::routes::now()+((30_i64<<attempts.min(7)).min(3600))*1000).bind(crate::routes::now()).bind(id).execute(&s.db).await?;}Ok(())
        }.await;
            if let Err(e) = result {
                tracing::error!(error=%e,"Archive queue could not advance");
            }
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;
    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in entries {
            writer
                .start_file(
                    *name,
                    SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .unwrap();
            std::io::Write::write_all(&mut writer, data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }
    #[test]
    fn manifest_keeps_samples_presets_and_covers_skips_executables_and_nested_archives() {
        let bytes = zip(&[
            ("Pack/kick.wav", b"wave"),
            ("Pack/chain.fst", b"FLhd"),
            ("Pack/cover.png", b"png"),
            ("Pack/readme.txt", b"license"),
            ("run.sh", b"no"),
            ("nested.zip", b"no"),
        ]);
        let entries = manifest(std::io::Cursor::new(&bytes), bytes.len() as u64).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].path, "Pack/kick.wav");
        assert!(
            r9_cloud_library::archive::data_start(
                &mut std::io::Cursor::new(&bytes),
                &entries[0],
                bytes.len() as u64
            )
            .unwrap()
                > 0
        );
    }
    #[test]
    fn rejects_unsafe_paths_and_collisions() {
        for path in [
            "../escape.wav",
            "/absolute.wav",
            "a\\b.wav",
            "a/./b.wav",
            "C:/x.wav",
        ] {
            assert!(!safe_path(path));
        }
        let bytes = zip(&[("Kick.wav", b"a"), ("kick.wav", b"b")]);
        let entries=manifest(std::io::Cursor::new(&bytes), bytes.len() as u64).unwrap();
        assert_eq!(entries.len(),1,"case collision must never emit two outputs");
    }
    #[test]
    fn zip64_directory_is_bounded_before_allocation() {
        let mut bytes = zip(&[("a.wav", b"a")]);
        let i = bytes.len() - 22;
        bytes[i + 10..i + 12].copy_from_slice(&65535u16.to_le_bytes());
        assert!(central_bounds(&mut std::io::Cursor::new(&bytes), bytes.len() as u64).is_err());
    }
}
