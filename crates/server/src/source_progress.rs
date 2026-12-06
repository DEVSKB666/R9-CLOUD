//! Small owner-only progress snapshots. Counts are read from one SQLite snapshot;
//! acknowledged metadata is counted only after the PostgreSQL publication commit.
use crate::{
    auth::Claims,
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::Result;
use axum::{
    extract::{FromRequestParts, State},
    http::{header, request::Parts},
    Json,
};
use rusqlite::OptionalExtension;
use samplevault_library::cloud::{content_version, DriveFile, WatchRoot};
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::{HashMap, HashSet};

pub struct ProgressOwner;
impl FromRequestParts<AppState> for ProgressOwner {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, s: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(ApiError::unauthenticated)?;
        let Claims { sub, .. } = s.verifier.verify(token).await?;
        let owner = !s.config.owner_user_id.is_empty() && sub == s.config.owner_user_id;
        if !owner {
            // Other staff roles all hold admin.read; resolved on the read-only pool.
            let staff: Option<String> = sqlx::query_scalar("SELECT role FROM admin_members WHERE user_id=$1")
                .bind(&sub)
                .fetch_optional(&s.status_db)
                .await?;
            if staff.as_deref().and_then(crate::rbac::Role::assignable).is_none() {
                return Err(ApiError::forbidden());
            }
        }
        let status: Option<String> = sqlx::query_scalar("SELECT status FROM users WHERE id=$1")
            .bind(sub)
            .fetch_optional(&s.status_db)
            .await?;
        if status.as_deref() != Some("active") {
            return Err(ApiError::forbidden());
        }
        Ok(Self)
    }
}
pub async fn progress(
    State(s): State<AppState>,
    _: ProgressOwner,
) -> ApiResult<(axum::http::HeaderMap, Json<Value>)> {
    let modes = sqlx::query("SELECT root_id,zip_mode FROM drive_root_options")
        .fetch_all(&s.status_db)
        .await?
        .into_iter()
        .map(|r| {
            (
                r.get::<String, _>("root_id"),
                r.get::<String, _>("zip_mode"),
            )
        })
        .collect::<HashMap<_, _>>();
    let mut jobs = HashMap::<(String, String), String>::new();
    for row in sqlx::query("SELECT payload,error FROM source_jobs WHERE kind='zip' AND state IN ('retry','failed') AND error!=''").fetch_all(&s.status_db).await? {
  let payload:Value=serde_json::from_str(&row.get::<String,_>("payload")).unwrap_or_default();
  if let (Some(id),Some(root))=(payload["file"]["id"].as_str(),payload["rootId"].as_str()){
   if let (Ok((_,current,_)),Ok(recorded))=(s.sources.catalog.resource(id),serde_json::from_value::<DriveFile>(payload["file"].clone())){
    if content_version(&current)==content_version(&recorded){jobs.insert((root.into(),id.into()),row.get("error"));}
   }
  }
 }
    let roots = s
        .sources
        .catalog
        .roots()?
        .iter()
        .map(|root| {
            snapshot(
                &s,
                root,
                modes
                    .get(&root.id)
                    .map(|v| v != "off")
                    .unwrap_or(root.auto_zip),
                &jobs,
            )
        })
        .collect::<Result<Vec<_>>>()?;
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    Ok((
        headers,
        Json(json!({"checkedAt":crate::routes::now(),"roots":roots})),
    ))
}
fn snapshot(
    s: &AppState,
    root: &WatchRoot,
    zip_enabled: bool,
    job_errors: &HashMap<(String, String), String>,
) -> Result<Value> {
    let mut db = s.sources.catalog.library.connect()?;
    let tx = db.transaction()?;
    let (enabled, initialized): (bool, bool) = tx.query_row(
        "SELECT enabled,initialized FROM drive_watches WHERE id=?1",
        [&root.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (folders,done,failed):(i64,i64,i64)=tx.query_row("SELECT count(*),COALESCE(sum(done),0),COALESCE(sum(CASE WHEN error!='' THEN 1 ELSE 0 END),0) FROM drive_scan_pages WHERE root_id=?1 AND folder_id NOT LIKE '@retry:%'",[&root.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
    let entry_failures:i64=tx.query_row("SELECT count(*) FROM drive_scan_pages WHERE root_id=?1 AND folder_id LIKE '@retry:%' AND done=0",[&root.id],|r|r.get(0))?;
    let mut packs = vec![];
    let mut ordinary_total = 0_i64;
    let mut ordinary_done = 0_i64;
    let mut failures = failed + entry_failures;
    {
        let mut st=tx.prepare("SELECT n.pack_id,n.pack,count(*) AS total,sum(CASE WHEN p.file_id IS NULL THEN 0 ELSE 1 END) AS pending,sum(CASE WHEN p.error IS NOT NULL AND p.error!='' THEN 1 ELSE 0 END) AS errors FROM drive_nodes n LEFT JOIN drive_publications p ON p.root_id=n.root_id AND p.file_id=n.file_id WHERE n.root_id=?1 AND n.removed=0 AND n.sample_id IS NOT NULL GROUP BY n.pack_id,n.pack ORDER BY n.pack")?;
        for row in st.query_map([&root.id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })? {
            let (id, name, total, pending, errors) = row?;
            ordinary_total += total;
            ordinary_done += total - pending;
            failures += errors;
            packs.push(json!({"id":id,"name":name,"kind":"folder","total":total,"completed":total-pending,"known":initialized,"errors":errors}));
        }
    }
    // Legacy completed ZIPs have manifests but no progress record; derive their
    // exact audio count from unique current-version members (never from file size).
    let mut members = HashMap::<(String, String), HashSet<String>>::new();
    {
        let mut st = tx.prepare("SELECT value FROM settings WHERE key GLOB 'zip-location:*'")?;
        for row in st.query_map([], |r| r.get::<_, String>(0))? {
            let value: Value = serde_json::from_str(&row?)?;
            if let (Some(archive), Some(version), Some(entry)) = (
                value["archive"].as_str(),
                value["archiveVersion"].as_str(),
                value["entry"].as_str(),
            ) {
                members
                    .entry((archive.into(), version.into()))
                    .or_default()
                    .insert(entry.into());
            }
        }
    }
    let archives = {
        let mut st=tx.prepare("SELECT payload FROM drive_nodes WHERE root_id=?1 AND removed=0 AND lower(json_extract(payload,'$.name')) LIKE '%.zip'")?;
        let values = st
            .query_map([&root.id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        values
    };
    let mut zip_total = 0_i64;
    let mut zip_done = 0_i64;
    let mut unknown_archives = 0;
    let mut ignored_archives = 0;
    for value in archives {
        let file: DriveFile = serde_json::from_str(&value)?;
        if file.mime_type == "application/vnd.google-apps.shortcut" {
            continue;
        }
        if !zip_enabled {
            ignored_archives += 1;
            continue;
        }
        let version = content_version(&file);
        let key = format!("zip-v8:{}:{}:{version}", root.id, file.id);
        let complete: Option<String> = tx
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        let progress: Option<String> = tx
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                [format!("zip-progress-v1:{}:{}:{version}", root.id, file.id)],
                |r| r.get(0),
            )
            .optional()?;
        let progress = progress.and_then(|v| serde_json::from_str::<Value>(&v).ok());
        let total = progress
            .as_ref()
            .and_then(|p| p["total"].as_i64())
            .or_else(|| {
                if complete.as_deref() == Some("complete") {
                    Some(
                        members
                            .get(&(file.id.clone(), version.clone()))
                            .map(HashSet::len)
                            .unwrap_or(0) as i64,
                    )
                } else {
                    None
                }
            });
        let completed = if complete.as_deref() == Some("complete") {
            total.unwrap_or(0)
        } else {
            progress
                .as_ref()
                .and_then(|p| p["completed"].as_i64())
                .unwrap_or(0)
        };
        if total.is_none() {
            unknown_archives += 1;
        }
        let error = job_errors.get(&(root.id.clone(), file.id.clone()));
        if error.is_some() {
            failures += 1;
        }
        zip_total += total.unwrap_or(0);
        zip_done += completed;
        packs.push(json!({"id":format!("zip:{}",file.id),"name":file.name,"kind":"zip","total":total,"completed":completed,"known":initialized && total.is_some(),"errors":usize::from(error.is_some())}));
    }
    let total = ordinary_total + zip_total;
    let completed = ordinary_done + zip_done;
    let known = initialized && unknown_archives == 0;
    let phase = if !enabled {
        "paused"
    } else if failures > 0 {
        "attention"
    } else if !initialized {
        "discovering"
    } else if unknown_archives > 0 {
        "reading-archives"
    } else if completed < total {
        "publishing"
    } else if total == 0 {
        "empty"
    } else {
        "complete"
    };
    tx.commit()?;
    Ok(
        json!({"id":root.id,"name":root.name,"enabled":enabled,"phase":phase,"known":known,"total":if known{Some(total)}else{None},"discovered":total,"completed":completed,"pending":total-completed,"errors":failures,"foldersDone":done,"foldersDiscovered":folders,"unknownArchives":unknown_archives,"ignoredArchives":ignored_archives,"packs":packs}),
    )
}
