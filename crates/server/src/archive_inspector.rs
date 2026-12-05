//! Owner inspector: which archives a source contains, what is inside them and
//! why some members never reached the catalog.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use samplevault_library::{archive, cloud::DriveFile};
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::{BTreeMap, HashSet};

fn safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() < 256
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
fn explain(error: &str) -> String {
    if error.contains("Unsafe ZIP path") {
        "ชื่อไฟล์ใน ZIP ใช้ backslash/อักขระที่เวอร์ชันก่อนปฏิเสธทั้งแพ็ก (แก้ไขแล้ว ให้กดลองใหม่)".into()
    } else if error.contains("cannot parse integer") {
        "Google Drive ไม่ส่งขนาดไฟล์ ทำให้งานเดิมอ่าน metadata ไม่ได้".into()
    } else if error.contains("ZIP audio/archive exceeds") || error.contains("512 MB") {
        "ไฟล์เสียงใน ZIP เกิน 512 MB".into()
    } else if error.contains("Source was removed") {
        "แหล่งเสียงเดิมถูกลบออกแล้ว งานนี้ไม่ได้ใช้งาน".into()
    } else if error.contains("Could not create extraction folder") {
        "สร้างโฟลเดอร์แตกไฟล์บน Drive ไม่สำเร็จ".into()
    } else if error.is_empty() {
        String::new()
    } else {
        error.into()
    }
}
fn basename(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

pub async fn archives(
    State(s): State<AppState>,
    _owner: crate::rbac::Staff<crate::rbac::perm::Read>,
    Path(root): Path<String>,
) -> ApiResult<Json<Value>> {
    if !safe_id(&root) || !s.sources.catalog.roots()?.iter().any(|r| r.id == root) {
        return Err(ApiError::not_found());
    }
    let nodes: Vec<(String, String)> = (|| -> anyhow::Result<Vec<(String, String)>> {
        let db = s.sources.catalog.library.connect()?;
        let mut stmt = db
            .prepare("SELECT file_id,path FROM drive_nodes WHERE root_id=?1 AND removed=0 AND lower(path) LIKE '%.zip' ORDER BY path")?;
        let rows = stmt
            .query_map([&root], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })()?;
    let jobs = sqlx::query(
        "SELECT id,payload,state,attempts,error FROM source_jobs WHERE kind='zip'",
    )
    .fetch_all(&s.db)
    .await?;
    let assets = sqlx::query("SELECT payload FROM source_assets")
        .fetch_all(&s.db)
        .await?;
    let extract_jobs = sqlx::query("SELECT zip_file_id,state,error FROM drive_archive_jobs")
        .fetch_all(&s.db)
        .await?;
    let mut imported: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in &assets {
        let payload: String = row.get("payload");
        if let Ok(v) = serde_json::from_str::<Value>(&payload) {
            if let (Some(id), Some(entry)) = (v["archive"].as_str(), v["entry"].as_str()) {
                imported.entry(id.into()).or_default().push(entry.into());
            }
        }
    }
    let mut by_file: BTreeMap<String, (String, i64, String, Value)> = BTreeMap::new();
    for row in &jobs {
        let id: String = row.get("id");
        let Some(file) = id.strip_prefix("zip:").and_then(|v| v.split(':').next()) else {
            continue;
        };
        if by_file.contains_key(file) {
            continue;
        }
        let payload: String = row.get("payload");
        let parsed: Value = serde_json::from_str(&payload).unwrap_or(json!({}));
        by_file.insert(
            file.into(),
            (
                row.get::<String, _>("state"),
                row.get::<i64, _>("attempts"),
                row.get::<String, _>("error"),
                parsed["file"].clone(),
            ),
        );
    }
    let mut result = Vec::new();
    for (file, path) in nodes {
        let (state, attempts, error, drive_file) = by_file
            .remove(&file)
            .unwrap_or(("not-started".into(), 0, String::new(), Value::Null));
        let extraction = extract_jobs.iter().find(|r| {
            r.get::<String, _>("zip_file_id") == file
                && r.get::<String, _>("state") != "complete"
        });
        let entries = imported.get(&file).cloned().unwrap_or_default();
        result.push(json!({
            "id":file,
            "name":basename(&path),
            "path":path,
            "size":drive_file["size"].as_str().unwrap_or("").parse::<u64>().unwrap_or(0),
            "modifiedTime":drive_file["modifiedTime"].as_str().unwrap_or(""),
            "state":state,
            "attempts":attempts,
            "error":error,
            "reason":explain(&error),
            "extractionState":extraction.map(|r|r.get::<String,_>("state")),
            "extractionError":extraction.map(|r|r.get::<String,_>("error")),
            "imported":entries.len(),
            "sampleEntries":entries.iter().take(3).cloned().collect::<Vec<_>>(),
        }));
    }
    let total = result.len();
    let ready = result
        .iter()
        .filter(|v| v["state"] == "complete")
        .count();
    let problems = result
        .iter()
        .filter(|v| v["state"] != "complete" && v["state"] != "not-started")
        .count();
    let sounds: usize = result
        .iter()
        .map(|v| v["imported"].as_u64().unwrap_or(0) as usize)
        .sum();
    Ok(Json(
        json!({"rootId":root,"archives":result,"summary":{"total":total,"ready":ready,"problems":problems,"sounds":sounds}}),
    ))
}

pub async fn entries(
    State(s): State<AppState>,
    _owner: crate::rbac::Staff<crate::rbac::perm::Read>,
    Path((root, file)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    if !safe_id(&root) || !safe_id(&file) {
        return Err(ApiError::bad("Invalid archive ID"));
    }
    let row = sqlx::query(
        "SELECT payload FROM source_jobs WHERE kind='zip' AND id LIKE $1 ORDER BY created_at DESC LIMIT 1",
    )
    .bind(format!("zip:{}:%", file))
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    let payload: String = row.get("payload");
    let parsed: Value = serde_json::from_str(&payload).unwrap_or(json!({}));
    let drive: DriveFile = serde_json::from_value(parsed["file"].clone())
        .map_err(|_| ApiError::bad("Drive metadata for this archive is incomplete"))?;
    let size = drive
        .size
        .parse::<u64>()
        .map_err(|_| ApiError::bad("Google Drive ไม่ส่งขนาดไฟล์ ZIP"))?;
    let source = crate::remote_audio::RemoteAudio::archive(&s, &drive)?.for_index(&s, &drive);
    let items = tokio::task::spawn_blocking(move || {
        archive::inspect(source, size, 200 * 1024 * 1024 * 1024)
    })
    .await
    .map_err(|e| ApiError::bad(e.to_string()))??;
    let rows = sqlx::query("SELECT payload FROM source_assets WHERE payload LIKE $1")
        .bind(format!("%\"archive\":\"{}\"%", file))
        .fetch_all(&s.db)
        .await?;
    let mut known: HashSet<String> = HashSet::new();
    for row in rows {
        if let Ok(v) = serde_json::from_str::<Value>(&row.get::<String, _>("payload")) {
            if let Some(entry) = v["entry"].as_str() {
                known.insert(
                    archive::normalize_member_path(entry.as_bytes(), false).unwrap_or_else(|| entry.into()),
                );
            }
        }
    }
    let mut ready = 0usize;
    let mut skipped = 0usize;
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let values: Vec<Value> = items
        .into_iter()
        .map(|item| {
            if item.status == "ready" {
                ready += 1;
            } else {
                skipped += 1;
                if !item.reason.is_empty() {
                    *reasons.entry(item.reason.clone()).or_default() += 1;
                }
            }
            let normalized =
                archive::normalize_member_path(item.path.as_bytes(), item.directory);
            let imported = normalized
                .as_deref()
                .is_some_and(|p| known.contains(p));
            json!({
                "path":item.path,
                "bytes":item.bytes,
                "compressed":item.compressed,
                "directory":item.directory,
                "kind":item.kind,
                "status":item.status,
                "reason":item.reason,
                "imported":imported,
            })
        })
        .collect();
    Ok(Json(
        json!({"rootId":root,"fileId":file,"items":values,"summary":{"total":values.len(),"ready":ready,"skipped":skipped,"imported":known.len(),"reasons":reasons}}),
    ))
}

pub async fn retry(
    State(s): State<AppState>,
    crate::rbac::Staff(actor, ..): crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Path((root, file)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    if !safe_id(&root) || !safe_id(&file) {
        return Err(ApiError::bad("Invalid archive ID"));
    }
    let updated = sqlx::query(
        "UPDATE source_jobs SET state='queued',attempts=0,next_attempt=0,error='' WHERE kind='zip' AND id LIKE $1",
    )
    .bind(format!("zip:{}:%", file))
    .execute(&s.db)
    .await?
    .rows_affected();
    let _ = (|| -> anyhow::Result<()> {
        let db = s.sources.catalog.library.connect()?;
        db.execute(
            "DELETE FROM settings WHERE key LIKE ?1",
            [format!("zip-v8:{}:{}:%", root, file)],
        )?;
        Ok(())
    })();
    s.sources.wake.notify_one();
    crate::admin::audit_now(&s, &actor.sub, "archive.retry", &file, json!({"root": root, "jobs": updated}), "Retried archive indexing").await?;
    Ok(Json(json!({"ok":true,"jobs":updated})))
}
