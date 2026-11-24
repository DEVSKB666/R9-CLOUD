//! One selected archive at a time. Unpack to stdout, upload verified members,
//! then move the completed staging folder into the watched Drive root.
use crate::{
    sampledrive::{self, MAX_ARCHIVE},
    AppState,
};
use anyhow::{ensure, Context, Result};
use samplevault_library::{
    archive::{distributable, ignored_member, safe_member_path},
    cloud::WatchRoot,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
const CHUNK: usize = 8 * 1024 * 1024;
const MAX_MEMBER: u64 = 1024 * 1024 * 1024;
const MAX_EXPANDED: u64 = 20 * 1024 * 1024 * 1024;

fn work_dir(s: &AppState, job: &str) -> PathBuf {
    s.config.cloud_data_dir.join("sampledrive").join(job)
}
fn tar_program() -> &'static str {
    if cfg!(target_os = "macos") {
        "/usr/bin/bsdtar"
    } else {
        "bsdtar"
    }
}
async fn active(s: &AppState, job: &str) -> Result<WatchRoot> {
    let row = sqlx::query("SELECT state,root_id FROM sampledrive_jobs WHERE id=$1")
        .bind(job)
        .fetch_one(&s.db)
        .await?;
    ensure!(
        row.get::<String, _>("state") == "running",
        "Import was cancelled"
    );
    let root = s
        .sources
        .catalog
        .roots()?
        .into_iter()
        .find(|r| r.id == row.get::<String, _>("root_id") && r.enabled)
        .context("Drive source is paused or removed. Enable it and retry.")?;
    ensure!(
        crate::sources::Sources::configured(s),
        "Google Drive is disconnected"
    );
    Ok(root)
}
async fn phase(s: &AppState, job: &str, value: &str) -> Result<()> {
    active(s, job).await?;
    ensure!(
        sqlx::query(
            "UPDATE sampledrive_jobs SET phase=$1,updated_at=$2 WHERE id=$3 AND state='running'"
        )
        .bind(value)
        .bind(crate::routes::now())
        .bind(job)
        .execute(&s.db)
        .await?
        .rows_affected()
            == 1,
        "Import was cancelled"
    );
    Ok(())
}
fn archive_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"PK\x05\x06")
        || bytes.starts_with(b"Rar!\x1a\x07\x00")
        || bytes.starts_with(b"Rar!\x1a\x07\x01\x00")
}
async fn download(s: &AppState, job: &str, url: &str, path: &Path) -> Result<()> {
    phase(s, job, "resolve").await?;
    let response = sampledrive::resolve(url).await?;
    download_response(s, job, response, path).await
}
pub(crate) async fn download_response(
    s: &AppState,
    job: &str,
    mut response: reqwest::Response,
    path: &Path,
) -> Result<()> {
    let resolved = response.url().to_string();
    let expected = response.content_length();
    if let Some(size) = expected {
        ensure!(
            size > 0 && size <= MAX_ARCHIVE,
            "Archive exceeds the 2 GiB limit"
        );
    }
    phase(s, job, "download").await?;
    sqlx::query("UPDATE sampledrive_jobs SET downloaded_bytes=0,total_bytes=$1 WHERE id=$2")
        .bind(expected.unwrap_or(0) as i64)
        .bind(job)
        .execute(&s.db)
        .await?;
    let mut file = tokio::fs::File::create(path).await?;
    let mut total = 0u64;
    let mut prefix = Vec::new();
    let mut reported = 0u64;
    while let Some(chunk) =
        tokio::time::timeout(Duration::from_secs(30), response.chunk()).await??
    {
        active(s, job).await?;
        total += chunk.len() as u64;
        ensure!(total <= MAX_ARCHIVE, "Archive exceeds the 2 GiB limit");
        ensure!(
            fs2::available_space(path.parent().unwrap())? > chunk.len() as u64 + 512 * 1024 * 1024,
            "Insufficient staging space; free disk space and retry"
        );
        if prefix.len() < 8 {
            prefix.extend_from_slice(&chunk[..(8 - prefix.len()).min(chunk.len())]);
            if prefix.len() >= 8 {
                ensure!(
                    archive_magic(&prefix),
                    "Source returned a web page or non-archive file. Provide a direct public ZIP/RAR URL and retry."
                );
            }
        }
        file.write_all(&chunk).await?;
        if total - reported >= 1024 * 1024 {
            sqlx::query(
                "UPDATE sampledrive_jobs SET downloaded_bytes=$1,updated_at=$2 WHERE id=$3",
            )
            .bind(total as i64)
            .bind(crate::routes::now())
            .bind(job)
            .execute(&s.db)
            .await?;
            reported = total;
        }
    }
    ensure!(
        total > 0 && archive_magic(&prefix),
        "Download is not a ZIP/RAR archive"
    );
    if let Some(size) = expected {
        ensure!(size == total, "Archive download was truncated");
    }
    file.flush().await?;
    sqlx::query("INSERT INTO sampledrive_resolutions(post_id,url,resolved_at) SELECT post_id,$1,$2 FROM sampledrive_jobs WHERE id=$3 ON CONFLICT(post_id) DO UPDATE SET url=excluded.url,resolved_at=excluded.resolved_at").bind(resolved).bind(crate::routes::now()).bind(job).execute(&s.db).await?;
    sqlx::query("UPDATE sampledrive_jobs SET downloaded_bytes=$1,total_bytes=$1 WHERE id=$2")
        .bind(total as i64)
        .bind(job)
        .execute(&s.db)
        .await?;
    Ok(())
}
fn members(list: &str) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    ensure!(
        list.lines().count() <= 20000,
        "Archive exceeds 20,000 entries"
    );
    for raw in list.lines() {
        let name = raw.trim_end_matches('/');
        ensure!(
            safe_member_path(name) && !name.contains(['*', '?', '[', ']']),
            "Unsafe or ambiguous archive path: {name}"
        );
        ensure!(
            seen.insert(name.to_owned()),
            "Archive contains duplicate paths"
        );
        if !raw.ends_with('/') && !ignored_member(name) && distributable(name) {
            out.push(name.into());
        }
    }
    ensure!(
        !out.is_empty(),
        "Archive contains no supported audio, preset or supporting files"
    );
    ensure!(
        out.iter()
            .any(|p| samplevault_library::audio::validate_audio_extension(Path::new(p)).is_ok()),
        "Sample pack contains no supported audio"
    );
    Ok(out)
}
async fn archive_members(path: &Path) -> Result<Vec<String>> {
    let mut child = Command::new(tar_program())
        .args(["-tf"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("Install libarchive-tools (bsdtar) on the backend to read ZIP/RAR packs")?;
    let mut data = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(120),
        child
            .stdout
            .take()
            .unwrap()
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut data),
    )
    .await??;
    ensure!(
        data.len() <= 8 * 1024 * 1024,
        "Archive listing exceeds 8 MiB"
    );
    ensure!(
        tokio::time::timeout(Duration::from_secs(30), child.wait())
            .await??
            .success(),
        "Cannot read archive. It may be encrypted, incomplete or unsupported."
    );
    members(std::str::from_utf8(&data).context("Archive paths must be UTF-8")?)
}
async fn extract(
    s: &AppState,
    job: &str,
    archive: &Path,
    name: &str,
    path: &Path,
) -> Result<(u64, String)> {
    // No member is extracted to a supplied filesystem path. bsdtar writes only stdout.
    let mut child = Command::new(tar_program())
        .arg("-xOf")
        .arg(archive)
        .arg("--")
        .arg(name)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdout.take().unwrap();
    let mut file = tokio::fs::File::create(path).await?;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    let mut hash = Sha256::new();
    loop {
        let n = tokio::time::timeout(Duration::from_secs(30), input.read(&mut buffer)).await??;
        if n == 0 {
            break;
        }
        active(s, job).await?;
        size += n as u64;
        ensure!(size <= MAX_MEMBER, "Archive member exceeds 1 GiB");
        ensure!(
            fs2::available_space(path.parent().unwrap())? > n as u64 + 512 * 1024 * 1024,
            "Insufficient staging space"
        );
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n]).await?;
    }
    ensure!(
        tokio::time::timeout(Duration::from_secs(30), child.wait())
            .await??
            .success(),
        "Cannot decode archive member; encrypted or damaged archive"
    );
    ensure!(
        size > 0,
        "Archive member is empty or a link; import stopped"
    );
    file.flush().await?;
    Ok((size, hex::encode(hash.finalize())))
}
async fn object_id(s: &AppState, job: &str, path: &str) -> Result<String> {
    if let Some(row) =
        sqlx::query("SELECT drive_id FROM sampledrive_outputs WHERE job_id=$1 AND path=$2")
            .bind(job)
            .bind(path)
            .fetch_optional(&s.db)
            .await?
    {
        return Ok(row.get("drive_id"));
    }
    let id = crate::drive_extract::drive_id(s).await?;
    sqlx::query("INSERT INTO sampledrive_outputs(job_id,path,drive_id) VALUES($1,$2,$3) ON CONFLICT(job_id,path) DO NOTHING").bind(job).bind(path).bind(&id).execute(&s.db).await?;
    Ok(
        sqlx::query("SELECT drive_id FROM sampledrive_outputs WHERE job_id=$1 AND path=$2")
            .bind(job)
            .bind(path)
            .fetch_one(&s.db)
            .await?
            .get("drive_id"),
    )
}
async fn object(s: &AppState, id: &str) -> Result<Option<Value>> {
    let response = s
        .http
        .get(format!("{}/files/{id}", s.sources.api()))
        .query(&[
            (
                "fields",
                "id,name,mimeType,parents,size,sha256Checksum,trashed,appProperties",
            ),
            ("supportsAllDrives", "true"),
        ])
        .bearer_auth(s.sources.token(s).await?)
        .send()
        .await?;
    if response.status().as_u16() == 404 {
        return Ok(None);
    }
    Ok(Some(response.error_for_status()?.json().await?))
}
fn path_hash(path: &str) -> String {
    hex::encode(Sha256::digest(path.as_bytes()))
}
fn owned(value: &Value, job: &str, path: &str) -> Result<()> {
    ensure!(
        value["trashed"] != true
            && value["appProperties"]["samplevault"] == "sampledrive"
            && value["appProperties"]["job"].as_str() == Some(job)
            && value["appProperties"]["path"].as_str() == Some(path_hash(path).as_str()),
        "Drive output ownership mismatch"
    );
    Ok(())
}
fn parent_is(value: &Value, parent: &str) -> bool {
    value["parents"]
        .as_array()
        .is_some_and(|p| p.iter().any(|v| v.as_str() == Some(parent)))
}
async fn folder(
    s: &AppState,
    job: &str,
    path: &str,
    name: &str,
    parent: Option<&str>,
) -> Result<String> {
    let id = object_id(s, job, path).await?;
    if object(s, &id).await?.is_none() {
        let mut body = json!({"id":id,"name":name,"mimeType":"application/vnd.google-apps.folder","appProperties":{"samplevault":"sampledrive","job":job,"path":path_hash(path)}});
        if let Some(parent) = parent {
            body["parents"] = json!([parent]);
        }
        let response = s
            .http
            .post(format!("{}/files", s.sources.api()))
            .query(&[("supportsAllDrives", "true")])
            .bearer_auth(s.sources.token(s).await?)
            .json(&body)
            .send()
            .await?;
        ensure!(
            response.status().is_success() || response.status().as_u16() == 409,
            "Could not create import folder in Drive"
        );
    }
    let value = object(s, &id).await?.context("Import folder is missing")?;
    owned(&value, job, path)?;
    ensure!(
        value["mimeType"] == "application/vnd.google-apps.folder",
        "Import folder has wrong type"
    );
    if let Some(parent) = parent {
        ensure!(
            parent_is(&value, parent),
            "Import folder was moved outside staging"
        );
    }
    Ok(id)
}
async fn upload(
    s: &AppState,
    job: &str,
    name: &str,
    parent: &str,
    file: &Path,
    size: u64,
    hash: &str,
) -> Result<()> {
    let id = object_id(s, job, name).await?;
    if object(s, &id).await?.is_none() {
        let api = s.sources.api();
        let base = if api == "https://www.googleapis.com/drive/v3" {
            "https://www.googleapis.com/upload/drive/v3".into()
        } else {
            format!("{api}/upload")
        };
        let response=s.http.post(format!("{base}/files")).query(&[("uploadType","resumable"),("fields","id"),("supportsAllDrives","true")]).header("X-Upload-Content-Type","application/octet-stream").header("X-Upload-Content-Length",size).bearer_auth(s.sources.token(s).await?).json(&json!({"id":id,"name":name.rsplit('/').next().unwrap(),"parents":[parent],"appProperties":{"samplevault":"sampledrive","job":job,"path":path_hash(name)}})).send().await?.error_for_status()?;
        let session = crate::drive_extract::upload_url(
            s,
            response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .context("Drive did not return an upload session")?,
        )?;
        let mut file = tokio::fs::File::open(file).await?;
        let mut offset = 0u64;
        while offset < size {
            active(s, job).await?;
            let count = ((size - offset) as usize).min(CHUNK);
            let mut body = vec![0u8; count];
            file.read_exact(&mut body).await?;
            let end = offset + count as u64;
            let response = s
                .http
                .put(session.clone())
                .header(
                    "Content-Range",
                    format!("bytes {offset}-{}/{size}", end - 1),
                )
                .header("Content-Length", count)
                .bearer_auth(s.sources.token(s).await?)
                .body(body)
                .send()
                .await?;
            if response.status().as_u16() == 308 {
                ensure!(
                    crate::drive_extract::acknowledged(&response, size)? == end && end < size,
                    "Unexpected upload acknowledgment"
                );
            } else {
                ensure!(
                    response.status().is_success() && end == size,
                    "Drive upload failed or completed early"
                );
            }
            offset = end;
        }
    }
    let value = object(s, &id)
        .await?
        .context("Drive upload did not create a file")?;
    owned(&value, job, name)?;
    ensure!(
        parent_is(&value, parent)
            && value["size"].as_str().and_then(|v| v.parse::<u64>().ok()) == Some(size)
            && value["sha256Checksum"].as_str() == Some(hash),
        "Drive size or SHA-256 verification failed"
    );
    sqlx::query("UPDATE sampledrive_outputs SET sha256=$1,bytes=$2 WHERE job_id=$3 AND path=$4")
        .bind(hash)
        .bind(size as i64)
        .bind(job)
        .bind(name)
        .execute(&s.db)
        .await?;
    Ok(())
}
async fn run(s: &AppState, job: &str) -> Result<()> {
    let root = active(s, job).await?;
    let row=sqlx::query("SELECT p.download,p.direct,j.folder_id,j.phase FROM sampledrive_jobs j JOIN sampledrive_packs p ON p.id=j.post_id WHERE j.id=$1").bind(job).fetch_one(&s.db).await?;
    let direct: String = row.get("direct");
    let source: String = if direct.is_empty() {
        row.get("download")
    } else {
        direct
    };
    let destination = object(s, &root.id)
        .await?
        .context("Destination Drive folder no longer exists")?;
    ensure!(
        destination["mimeType"] == "application/vnd.google-apps.folder"
            && destination["trashed"] != true,
        "Destination is not an active Drive folder"
    );
    let folder_id: String = row.get("folder_id");
    if row.get::<String, _>("phase") == "publish" && !folder_id.is_empty() {
        if let Some(value) = object(s, &folder_id).await? {
            owned(&value, job, "")?;
            if parent_is(&value, &root.id) {
                return finish(s, job, &root.id).await;
            }
        }
    }
    let dir = work_dir(s, job);
    tokio::fs::create_dir_all(&dir).await?;
    let archive = dir.join("archive.bin");
    download(s, job, &source, &archive).await?;
    import_archive(s, job, &archive).await
}
pub(crate) async fn import_archive(s: &AppState, job: &str, archive: &Path) -> Result<()> {
    let root = active(s, job).await?;
    let title:String=sqlx::query("SELECT p.title FROM sampledrive_jobs j JOIN sampledrive_packs p ON p.id=j.post_id WHERE j.id=$1").bind(job).fetch_one(&s.db).await?.get("title");
    let dir = work_dir(s, job);
    tokio::fs::create_dir_all(&dir).await?;
    phase(s, job, "inspect").await?;
    let paths = archive_members(archive).await?;
    sqlx::query(
        "UPDATE sampledrive_jobs SET total_files=$1,completed_files=0,uploaded_bytes=0 WHERE id=$2",
    )
    .bind(paths.len() as i64)
    .bind(job)
    .execute(&s.db)
    .await?;
    let pack_folder = folder(s, job, "", &title, None).await?;
    ensure!(
        !parent_is(
            &object(s, &pack_folder)
                .await?
                .context("Staging folder disappeared")?,
            &root.id
        ),
        "Import staging folder is already in the watched source"
    );
    sqlx::query("UPDATE sampledrive_jobs SET folder_id=$1 WHERE id=$2")
        .bind(&pack_folder)
        .bind(job)
        .execute(&s.db)
        .await?;
    let temp = dir.join("member.bin");
    let mut total = 0u64;
    for (index, path) in paths.iter().enumerate() {
        phase(s, job, "extract").await?;
        let (size, hash) = tokio::time::timeout(
            Duration::from_secs(300),
            extract(s, job, archive, path, &temp),
        )
        .await??;
        total += size;
        ensure!(
            total <= MAX_EXPANDED,
            "Pack exceeds the 20 GiB expanded limit"
        );
        let mut parent = pack_folder.clone();
        let mut prefix = String::new();
        let segments = path.split('/').collect::<Vec<_>>();
        for segment in &segments[..segments.len() - 1] {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(segment);
            parent = folder(s, job, &format!("{prefix}/"), segment, Some(&parent)).await?;
        }
        phase(s, job, "upload").await?;
        upload(s, job, path, &parent, &temp, size, &hash).await?;
        tokio::fs::remove_file(&temp).await?;
        sqlx::query("UPDATE sampledrive_jobs SET completed_files=$1,uploaded_bytes=$2,updated_at=$3 WHERE id=$4").bind(index as i64+1).bind(total as i64).bind(crate::routes::now()).bind(job).execute(&s.db).await?;
    }
    phase(s, job, "publish").await?;
    let value = object(s, &pack_folder)
        .await?
        .context("Staging folder disappeared")?;
    owned(&value, job, "")?;
    if !parent_is(&value, &root.id) {
        let parents = value["parents"]
            .as_array()
            .context("Staging folder has no parent list")?
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let response = s
            .http
            .patch(format!("{}/files/{pack_folder}", s.sources.api()))
            .query(&[
                ("addParents", root.id.as_str()),
                ("removeParents", parents.as_str()),
                ("supportsAllDrives", "true"),
            ])
            .bearer_auth(s.sources.token(s).await?)
            .json(&json!({}))
            .send()
            .await?;
        response.error_for_status()?;
    }
    let value = object(s, &pack_folder)
        .await?
        .context("Published folder disappeared")?;
    owned(&value, job, "")?;
    ensure!(
        parent_is(&value, &root.id),
        "Pack was not moved into the watched source"
    );
    finish(s, job, &root.id).await
}
async fn finish(s: &AppState, job: &str, root: &str) -> Result<()> {
    s.sources.catalog.update_root(root, "rescan")?;
    s.sources.wake.notify_one();
    sqlx::query("UPDATE sampledrive_jobs SET state='complete',phase='indexed-pending',error='',updated_at=$1 WHERE id=$2 AND state='running'").bind(crate::routes::now()).bind(job).execute(&s.db).await?;
    Ok(())
}
pub fn start(s: AppState) {
    tokio::spawn(async move {
        // Same single backend/worker deployment model as the existing Drive workers.
        if let Err(e) =
            sqlx::query("UPDATE sampledrive_jobs SET state='queued' WHERE state='running'")
                .execute(&s.db)
                .await
        {
            tracing::error!(error=%e,"SampleDrive queue recovery failed");
            return;
        }
        loop {
            if s.sources.publication_pending(){tokio::time::sleep(Duration::from_secs(5)).await;continue;}
            match work_one(&s).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => tracing::warn!(error=%e,"SampleDrive worker failed"),
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}
pub(crate) async fn work_one(s: &AppState) -> Result<bool> {
    let Some(row) = sqlx::query(
        "SELECT id FROM sampledrive_jobs WHERE state='queued' ORDER BY created_at LIMIT 1",
    )
    .fetch_optional(&s.db)
    .await?
    else {
        return Ok(false);
    };
    let id: String = row.get("id");
    ensure!(
        uuid::Uuid::parse_str(&id).is_ok(),
        "Invalid import job identity"
    );
    if sqlx::query("UPDATE sampledrive_jobs SET state='running',error='',updated_at=$1 WHERE id=$2 AND state='queued'").bind(crate::routes::now()).bind(&id).execute(&s.db).await?.rows_affected()==0 {return Ok(true)}
    if let Err(e) = run(s, &id).await {
        tracing::warn!(job=%id,error=%e,"SampleDrive import stopped");
        sqlx::query("UPDATE sampledrive_jobs SET state='failed',error=$1,updated_at=$2 WHERE id=$3 AND state='running'").bind(e.to_string().chars().take(500).collect::<String>()).bind(crate::routes::now()).bind(&id).execute(&s.db).await?;
    }
    // Only this worker's UUID directory, containing an archive and one member, is removed.
    let dir = work_dir(s, &id);
    if dir.exists() {
        tokio::fs::remove_dir_all(dir).await?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listing_rejects_paths_and_keeps_only_distributable_files() {
        for p in [
            "../outside.wav\n",
            "/absolute.wav\n",
            "C:/bad.wav\n",
            "a/../b.wav\n",
            "a*.wav\n",
            "a.wav\na.wav\n",
        ] {
            assert!(members(p).is_err(), "{p}");
        }
        assert_eq!(
            members("Drums/\nDrums/kick.wav\nsetup.exe\nreadme.txt\n").unwrap(),
            vec!["Drums/kick.wav", "readme.txt"]
        );
        assert!(!archive_magic(b"<html>oops"));
        assert!(archive_magic(b"Rar!\x1a\x07\x01\x00"));
    }
}
