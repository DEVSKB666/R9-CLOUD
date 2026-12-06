//! Owner pack lifecycle and live Drive browser.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
pub async fn packs(State(s): State<AppState>, _: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(&format!(
        "SELECT p.id,p.title,p.description,p.genre,p.status,m.value AS manual_cover,
            (SELECT MAX(cover_asset_id) FROM samples WHERE pack_id=p.id) AS cover,
            COALESCE(l.state,p.status) AS state,
            (SELECT COUNT(*) FROM samples a WHERE a.pack_id=p.id) AS sounds,
            (SELECT COUNT(*) FROM presets a WHERE a.pack_id=p.id) AS presets
         FROM packs p LEFT JOIN pack_lifecycle l ON l.pack_id=p.id
         LEFT JOIN metadata_overrides m ON m.logical_key=('pack:'||p.id) AND m.field='coverAssetId'
         WHERE NOT {leftover}
         ORDER BY p.title",
        leftover = crate::pack_registry::LEFTOVER_PACK,
    )).fetch_all(&s.db).await?;
    let mut result = vec![];
    for r in rows {
        let id: String = r.get("id");
        let tags: Option<String> = sqlx::query_scalar(
            "SELECT value FROM metadata_overrides WHERE logical_key=$1 AND field='tags'",
        )
        .bind(format!("pack:{id}"))
        .fetch_optional(&s.db)
        .await?;
        let sources =
            sqlx::query("SELECT DISTINCT root_id,file_id FROM asset_registry WHERE pack_id=$1")
                .bind(&id)
                .fetch_all(&s.db)
                .await?;
        let cover = r.get::<Option<String>, _>("manual_cover")
            .and_then(|raw| serde_json::from_str::<String>(&raw).ok())
            .or_else(|| r.get::<Option<String>, _>("cover"));
        result.push(json!({"id":id,"tags":tags.and_then(|t|serde_json::from_str::<Value>(&t).ok()).unwrap_or(json!([])),"coverAssetId":cover,"title":r.get::<String,_>("title"),"description":r.get::<String,_>("description"),"genre":r.get::<String,_>("genre"),"state":r.get::<String,_>("state"),"sounds":r.get::<i64,_>("sounds"),"presets":r.get::<i64,_>("presets"),"sources":sources.iter().map(|a|json!({"rootId":a.get::<String,_>("root_id"),"fileId":a.get::<String,_>("file_id")})).collect::<Vec<_>>()}));
    }
    Ok(Json(json!({"packs":result})))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Action {
    pub action: String,
}
pub async fn action(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(id): Path<String>,
    Json(input): Json<Action>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query("SELECT status,title FROM packs WHERE id=$1")
        .bind(&id)
        .fetch_optional(&s.db)
        .await?;
    let row = row.ok_or_else(ApiError::not_found)?;
    if input.action == "delete" {
        // Remove the pack from SampleVault entirely. Google Drive files are never touched;
        // exclusion markers stay behind so the next Drive scan does not re-import the pack.
        let before = json!({"status":row.get::<String,_>("status"),"title":row.get::<String,_>("title")});
        let mut tx = s.db.begin().await?;
        sqlx::query("INSERT INTO pack_lifecycle(pack_id,state,updated_at) VALUES($1,'deleted',$2) ON CONFLICT(pack_id) DO UPDATE SET state='deleted',updated_at=excluded.updated_at").bind(&id).bind(crate::routes::now()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO pack_source_exclusions(pack_id,root_id,file_id) SELECT pack_id,root_id,file_id FROM asset_registry WHERE pack_id=$1 AND file_id!='' ON CONFLICT DO NOTHING").bind(&id).execute(&mut *tx).await?;
        for sample in sqlx::query_scalar::<_, String>("SELECT id FROM samples WHERE pack_id=$1")
            .bind(&id)
            .fetch_all(&mut *tx)
            .await?
        {
            crate::sources::event_tx(&mut tx, &sample, "remove").await?;
        }
        if crate::production::enabled(&s) {
            sqlx::query("INSERT INTO pack_source_exclusions(pack_id,root_id,file_id)
                SELECT pack_id,root_id,file_id FROM catalog_extras WHERE pack_id=$1 ON CONFLICT DO NOTHING")
                .bind(&id).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM catalog_extras WHERE pack_id=$1")
                .bind(&id).execute(&mut *tx).await?;
        }
        for statement in [
            "DELETE FROM licenses WHERE sample_id IN(SELECT id FROM samples WHERE pack_id=$1)",
            "DELETE FROM collection_samples WHERE sample_id IN(SELECT id FROM samples WHERE pack_id=$1)",
            "DELETE FROM uploads WHERE sample_id IN(SELECT id FROM samples WHERE pack_id=$1)",
            "DELETE FROM source_assets WHERE sample_id IN(SELECT id FROM samples WHERE pack_id=$1)",
            "DELETE FROM asset_metadata_base WHERE asset_id IN(SELECT id FROM asset_registry WHERE pack_id=$1)",
            "DELETE FROM asset_metadata_effective WHERE asset_id IN(SELECT id FROM asset_registry WHERE pack_id=$1)",
            "DELETE FROM asset_cover_links WHERE asset_id IN(SELECT id FROM asset_registry WHERE pack_id=$1)",
            "DELETE FROM preset_sources WHERE preset_id IN(SELECT id FROM presets WHERE pack_id=$1)",
            "DELETE FROM presets WHERE pack_id=$1",
            "DELETE FROM samples WHERE pack_id=$1",
            "DELETE FROM pack_web_covers WHERE pack_id=$1",
            "DELETE FROM packs WHERE id=$1",
        ] {
            sqlx::query(statement).bind(&id).execute(&mut *tx).await?;
        }
        sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 OR logical_key IN(SELECT logical_key FROM asset_registry WHERE pack_id=$2)").bind(format!("pack:{id}")).bind(&id).execute(&mut *tx).await?;
        sqlx::query("DELETE FROM asset_registry WHERE pack_id=$1")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        crate::metadata::audit_tx(
            &mut tx,
            &owner.sub,
            "pack.delete",
            &id,
            before,
            json!({"purged":true}),
            "Owner removed the pack from SampleVault; Drive files untouched",
        )
        .await?;
        tx.commit().await?;
        return Ok(Json(json!({"ok":true})));
    }
    if input.action == "rescan" {
        for r in sqlx::query("SELECT DISTINCT root_id FROM asset_registry WHERE pack_id=$1")
            .bind(&id)
            .fetch_all(&s.db)
            .await?
        {
            let root: String = r.get("root_id");
            if !root.is_empty() {
                s.sources
                    .catalog
                    .update_root_audited(&root, "rescan", &owner.sub)?;
            }
        }
        s.sources.flush_audit(&s).await?;
        s.sources.wake.notify_one();
        return Ok(Json(json!({"ok":true})));
    }
    let state = match input.action.as_str() {
        "hide" => "draft",
        "publish" | "restore" => "published",
        _ => return Err(ApiError::bad("Unknown pack action")),
    };
    let mut tx = s.db.begin().await?;
    if input.action == "publish" {
        let available: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM (
                SELECT id FROM samples WHERE pack_id=$1 AND status='published'
                UNION ALL SELECT id FROM presets WHERE pack_id=$1 AND status='published'
            ) assets",
        ).bind(&id).fetch_one(&mut *tx).await?;
        if available == 0 {
            return Err(ApiError::conflict("Add a published sound or preset before publishing this pack"));
        }
    }
    sqlx::query("INSERT INTO pack_lifecycle(pack_id,state,updated_at) VALUES($1,$2,$3) ON CONFLICT(pack_id) DO UPDATE SET state=excluded.state,updated_at=excluded.updated_at").bind(&id).bind(state).bind(crate::routes::now()).execute(&mut *tx).await?;
    if input.action == "restore" {
        sqlx::query("DELETE FROM pack_source_exclusions WHERE pack_id=$1")
            .bind(&id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE packs SET status=$1 WHERE id=$2")
        .bind(if state == "published" {
            "published"
        } else {
            "draft"
        })
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    for a in sqlx::query("SELECT id FROM samples WHERE pack_id=$1")
        .bind(&id)
        .fetch_all(&mut *tx)
        .await?
    {
        crate::sources::event_tx(&mut tx, &a.get::<String, _>("id"), "upsert").await?;
    }
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        &format!("pack.{}", input.action),
        &id,
        json!({"status":row.get::<String,_>("status")}),
        json!({"state":state}),
        "Owner pack management",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Browse {
    #[serde(default = "root")]
    pub parent: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub page_token: String,
}
fn root() -> String {
    "root".into()
}
fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() < 256
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
pub async fn browse(
    State(s): State<AppState>,
    _: crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Query(q): Query<Browse>,
) -> ApiResult<Json<Value>> {
    if !safe_id(&q.parent) {
        return Err(ApiError::bad("Invalid folder ID"));
    }
    let escaped = q.text.replace('\\', "\\\\").replace('\'', "\\'");
    let query = format!(
        "'{}' in parents and trashed=false{}",
        q.parent,
        if escaped.is_empty() {
            String::new()
        } else {
            format!(" and name contains '{escaped}'")
        }
    );
    let data = s
        .sources
        .get(
            &s,
            "files",
            &[
                ("q", query),
                ("pageSize", "100".into()),
                ("pageToken", q.page_token),
                (
                    "fields",
                    "nextPageToken,files(id,name,mimeType,parents,version,size,webViewLink,sha256Checksum,md5Checksum,modifiedTime,trashed)".into(),
                ),
                ("supportsAllDrives", "true".into()),
                ("includeItemsFromAllDrives", "true".into()),
                ("orderBy", "folder,name".into()),
            ],
        )
        .await?;
    let roots = s.sources.catalog.roots()?;
    let mut items = vec![];
    for f in data["files"].as_array().into_iter().flatten() {
        let id = f["id"].as_str().unwrap_or("");
        let folder = f["mimeType"] == "application/vnd.google-apps.folder";
        let zip = f["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .ends_with(".zip");
        let mut item = f.clone();
        let mut root_id = String::new();
        let mut count = 0i64;
        {
            let db = s.sources.catalog.library.connect()?;
            let mut st = db
                .prepare("SELECT root_id,path FROM drive_nodes WHERE file_id=?1 AND removed=0")
                .map_err(anyhow::Error::from)?;
            let nodes = st
                .query_map([id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(anyhow::Error::from)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(anyhow::Error::from)?;
            for (rid, path) in nodes {
                root_id = rid;
                count=db.query_row("SELECT COUNT(*) FROM drive_nodes WHERE root_id=?1 AND removed=0 AND sample_id IS NOT NULL AND (file_id=?2 OR substr(path,1,length(?3)+1)=?3||'/')",rusqlite::params![root_id,id,path],|r|r.get(0)).map_err(anyhow::Error::from)?;
            }
        }
        if roots.iter().any(|r| r.id == id) {
            root_id = id.into();
        }
        let job=sqlx::query("SELECT state,error FROM drive_archive_jobs WHERE zip_file_id=$1 ORDER BY created_at DESC LIMIT 1").bind(id).fetch_optional(&s.db).await?;
        let mut state = if count > 0 {
            "imported"
        } else {
            "not_imported"
        }
        .to_owned();
        let mut error = String::new();
        if let Some(j) = job {
            let st: String = j.get("state");
            state = if st == "complete" {
                "imported".into()
            } else {
                st
            };
            error = j.get("error");
        }
        if zip {
            let file: samplevault_library::cloud::DriveFile =
                serde_json::from_value(f.clone()).map_err(anyhow::Error::from)?;
            let key = format!(
                "zip:{}:{}",
                id,
                samplevault_library::cloud::content_version(&file)
            );
            if let Some(j) = sqlx::query("SELECT state,error FROM source_jobs WHERE id=$1")
                .bind(key)
                .fetch_optional(&s.db)
                .await?
            {
                let status: String = j.get("state");
                state = if status == "complete" {
                    "imported".into()
                } else {
                    status
                };
                error = j.get("error");
            }
            let (pack, _, _) = crate::pack_registry::identity(file.name.as_str());
            if let Some(r) = sqlx::query("SELECT state FROM pack_lifecycle WHERE pack_id=$1")
                .bind(pack)
                .fetch_optional(&s.db)
                .await?
            {
                if r.get::<String, _>("state") == "deleted" {
                    state = "deleted".into();
                }
            }
        }
        if let Some(root) = roots.iter().find(|r| r.id == root_id) {
            if !root.enabled {
                state = "paused".into();
            } else if root.error.is_some() {
                state = if count > 0 { "partial" } else { "failed" }.into();
            } else if !root.initialized {
                state = if count > 0 { "partial" } else { "queued" }.into();
            }
        }
        let excluded: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM pack_source_exclusions WHERE file_id=$1")
                .bind(id)
                .fetch_one(&s.db)
                .await?;
        if excluded > 0 {
            state = "deleted".into();
        }
        item["folder"] = json!(folder);
        item["archive"] = json!(zip);
        item["rootId"] = json!(root_id);
        item["state"] = json!(state);
        item["count"] = json!(count);
        item["error"] = json!(error);
        items.push(item);
    }
    Ok(Json(
        json!({"items":items,"nextPageToken":data["nextPageToken"],"pollSeconds":30}),
    ))
}

pub async fn excluded(s: &AppState, root: &str, file: &str) -> anyhow::Result<bool> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pack_source_exclusions e WHERE e.root_id=$1 AND e.file_id=$2 AND NOT EXISTS(SELECT 1 FROM asset_registry a WHERE a.root_id=$1 AND a.file_id=$2 AND NOT EXISTS(SELECT 1 FROM pack_source_exclusions x WHERE x.pack_id=a.pack_id AND x.root_id=a.root_id AND x.file_id=a.file_id))",
    )
    .bind(root)
    .bind(file)
    .fetch_one(&s.db)
    .await?;
    Ok(n > 0)
}
