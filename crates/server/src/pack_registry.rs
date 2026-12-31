//! Shared identities and resumable relocation of application-owned outputs only.
use crate::{sources::CatalogWatch, AppState};
use anyhow::{ensure, Context, Result};
use r9_cloud_library::pack_layout::Layout;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;

pub(crate) struct ArchiveParent {
    pub identity: String,
    pub title: String,
    folder: String,
}

impl ArchiveParent {
    pub fn member_folder(&self, normalized_member: &str) -> String {
        match normalized_member.rsplit_once('/') {
            Some((folder, _)) if !folder.is_empty() => format!("{}/{folder}", self.folder),
            _ => self.folder.clone(),
        }
    }
}

/// The Drive folder is authoritative for a ZIP inside a named pack. Archives
/// directly under a watched source or a collection still define their own pack.
/// SQL (on alias `p`): an empty `packs` row left behind by a merge or a re-import:
/// its sounds moved to another pack (it is now an alias), or another pack with the
/// same title holds them. Rows are kept (audit, aliases); lists leave them out so a
/// pack never appears twice. A new, empty pack with its own title is not one.
pub(crate) const LEFTOVER_PACK: &str = "(NOT EXISTS(SELECT 1 FROM samples lx WHERE lx.pack_id=p.id) AND NOT EXISTS(SELECT 1 FROM presets lp WHERE lp.pack_id=p.id) AND (EXISTS(SELECT 1 FROM canonical_pack_aliases la WHERE la.alias_id=p.id) OR EXISTS(SELECT 1 FROM packs lo WHERE lo.id<>p.id AND lower(trim(lo.title))=lower(trim(p.title)) AND EXISTS(SELECT 1 FROM samples ly WHERE ly.pack_id=lo.id))))";

pub(crate) fn archive_parent(
    catalog: &r9_cloud_library::cloud::Catalog,
    root: &r9_cloud_library::cloud::WatchRoot,
    file: &r9_cloud_library::cloud::DriveFile,
    layout: &Layout,
) -> Result<Option<ArchiveParent>> {
    // A bundle with independently identified packs has its own boundaries.
    if layout.groups().len() != 1 {
        return Ok(None);
    }
    let root_prefix = format!("{}/", root.name);
    for parent in &file.parents {
        let Some(context) = catalog.context(root, parent)? else { continue; };
        let Some(relative) = context.path.strip_prefix(&root_prefix) else { return Ok(None); };
        let (top, sub) = relative.split_once('/').unwrap_or((relative, ""));
        if Layout::is_collection_folder(top) || top != context.pack {
            return Ok(None);
        }
        let stem = std::path::Path::new(&file.name)
            .file_stem().and_then(|value| value.to_str()).unwrap_or(&file.name);
        return Ok(Some(ArchiveParent {
            identity: context.pack_id,
            title: context.pack,
            folder: if sub.is_empty() { stem.into() } else { format!("{sub}/{stem}") },
        }));
    }
    Ok(None)
}

/// The Drive folder that holds organized packs. Trees made before the rename
/// keep the folder they have: it is found by its logical key, not its name.
pub const PACKS_FOLDER: &str = "R9 CLOUD Packs";
pub const LEGACY_PACKS_FOLDER: &str = "SampleVault Packs";
pub fn is_packs_folder(name: &str) -> bool {
    name == PACKS_FOLDER || name == LEGACY_PACKS_FOLDER
}
pub fn identity(title: &str) -> (String, String, String) {
    let pack = Layout::canonical(title);
    (
        hex::encode(Sha256::digest(format!("pack-v4:{}", pack.key))),
        pack.name,
        pack.product,
    )
}
/// Where a sound from a Drive folder (not an archive) goes before pack
/// organization places it: the pack organization made for its name when that
/// pack exists, otherwise its folder's own id. The named pack wins even when the
/// folder's own pack exists too. Checking the folder's pack first split one
/// upload in two: organization moved the first sounds to the named pack while
/// every later batch kept filling the folder's pack.
pub fn arriving_pack(
    title: &str,
    source_identity: &str,
    from_archive: bool,
    existing: &std::collections::HashMap<String, String>,
) -> String {
    let own = hex::encode(Sha256::digest(source_identity.as_bytes()));
    if from_archive || Layout::canonical(title).key.is_empty() {
        return own;
    }
    let named = identity(title).0;
    match existing.get(&named) {
        Some(existing_title) if existing_title == title => named,
        _ => own,
    }
}
/// Titles of the packs among `ids` that exist.
pub async fn pack_titles(
    s: &AppState,
    ids: impl IntoIterator<Item = String>,
) -> Result<std::collections::HashMap<String, String>> {
    let ids: Vec<String> = ids.into_iter().collect();
    let mut out = std::collections::HashMap::new();
    for chunk in ids.chunks(500) {
        let mut q = sqlx::QueryBuilder::<sqlx::Any>::new(
            "SELECT p.id,p.title,m.value AS import_name FROM packs p
             LEFT JOIN metadata_overrides m ON m.logical_key=('pack:'||p.id) AND m.field='importName'
             WHERE p.id IN (",
        );
        {
            let mut sep = q.separated(",");
            for id in chunk {
                sep.push_bind(id.clone());
            }
        }
        q.push(")");
        for r in crate::catalog_ingest::fetch_batch(&mut q, &s.db).await? {
            let title = r.get::<Option<String>, _>("import_name")
                .and_then(|raw| serde_json::from_str::<String>(&raw).ok())
                .unwrap_or_else(|| r.get::<String, _>("title"));
            out.insert(r.get::<String, _>("id"), title);
        }
    }
    Ok(out)
}
pub async fn destination(
    s: &AppState,
    title: &str,
    path: &str,
) -> Result<(String, String, String)> {
    let (computed, mut name, product) = identity(title);
    let id = resolve(s, &computed).await?;
    if id != computed {
        if let Some(row) = sqlx::query("SELECT title FROM canonical_packs WHERE id=$1")
            .bind(&id)
            .fetch_optional(&s.db)
            .await?
        {
            name = row.get("title");
        }
    }
    let primary = s
        .sources
        .catalog
        .roots()?
        .into_iter()
        .find(|r| r.primary && r.enabled)
        .context("Enable a primary Drive source before organizing packs")?;
    let container =
        crate::drive_extract::folder(s, "pack-root-v4", &primary.id, PACKS_FOLDER).await?;
    let folder =
        crate::drive_extract::folder(s, &format!("pack-v4:{id}"), &container, &name).await?;
    sqlx::query("INSERT INTO canonical_packs(id,title,folder_id) VALUES($1,$2,$3) ON CONFLICT(id) DO UPDATE SET title=excluded.title,folder_id=excluded.folder_id").bind(&id).bind(name).bind(&folder).execute(&s.db).await?;
    let path = if !product.is_empty() && path.split('/').next() != Some(product.as_str()) {
        format!("{product}/{path}")
    } else {
        path.into()
    };
    let mut parent = folder;
    let parts = path.split('/').collect::<Vec<_>>();
    let mut prefix = String::new();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        ensure!(
            !part.is_empty() && *part != ".." && *part != ".",
            "Unsafe pack folder"
        );
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        let key = hex::encode(Sha256::digest(format!("{id}:{prefix}")));
        parent = crate::drive_extract::folder(s, &format!("pack-v4:{key}"), &parent, part).await?;
    }
    Ok((id, parent, path))
}
async fn relocate(s: &AppState, file: &str, title: &str, path: &str) -> Result<()> {
    let (pack, parent, mut path) = destination(s, title, path).await?;
    if let Some(row) = sqlx::query("SELECT path FROM canonical_pack_files WHERE file_id=$1")
        .bind(file)
        .fetch_optional(&s.db)
        .await?
    {
        path = row.get("path");
    } else {
        if sqlx::query(
            "SELECT file_id FROM canonical_pack_files WHERE pack_id=$1 AND path=$2 AND file_id!=$3",
        )
        .bind(&pack)
        .bind(&path)
        .bind(file)
        .fetch_optional(&s.db)
        .await?
        .is_some()
        {
            let p = std::path::Path::new(&path);
            let stem = p.file_stem().unwrap_or_default().to_string_lossy();
            let ext = p
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            let name = format!("{stem} [{}]{ext}", &hex::encode(Sha256::digest(file))[..12]);
            path = p
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| format!("{}/{name}", p.display()))
                .unwrap_or(name);
        }
        sqlx::query("INSERT INTO canonical_pack_files(file_id,pack_id,path) VALUES($1,$2,$3) ON CONFLICT(file_id) DO NOTHING").bind(file).bind(&pack).bind(&path).execute(&s.db).await?;
    }
    let value = s
        .sources
        .get(
            s,
            &format!("files/{file}"),
            &[("fields", "id,parents,appProperties,trashed,name".into())],
        )
        .await?;
    ensure!(
        value["trashed"] != true
            && matches!(
                crate::drive_extract::app_mark(&value),
                Some("extract" | "sampledrive")
            ),
        "Only application-owned outputs may be moved"
    );
    let parents = value["parents"]
        .as_array()
        .context("File parents missing")?;
    let already = parents.iter().any(|p| p.as_str() == Some(parent.as_str()));
    if !already {
        for old in parents.iter().filter_map(Value::as_str) {
            let container = s
                .sources
                .get(
                    s,
                    &format!("files/{old}"),
                    &[("fields", "appProperties".into())],
                )
                .await?;
            ensure!(
                matches!(
                    crate::drive_extract::app_mark(&container),
                    Some("extract" | "sampledrive")
                ),
                "File was moved to a user-managed folder; organization paused for this file"
            );
        }
    }
    if !already || value["name"].as_str() != path.rsplit('/').next() {
        let old = parents
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(",");
        let mut query = vec![("supportsAllDrives", "true".to_owned())];
        if !already {
            query.push(("addParents", parent.clone()));
            query.push(("removeParents", old));
        }
        s.http
            .patch(format!("{}/files/{file}", s.sources.api()))
            .query(&query)
            .bearer_auth(s.sources.token(s).await?)
            .json(&json!({"name":path.rsplit('/').next().unwrap_or("asset")}))
            .send()
            .await?
            .error_for_status()?;
    }
    let verified = s
        .sources
        .get(
            s,
            &format!("files/{file}"),
            &[("fields", "parents,trashed".into())],
        )
        .await?;
    ensure!(
        verified["trashed"] != true
            && verified["parents"]
                .as_array()
                .is_some_and(|p| p.iter().any(|p| p.as_str() == Some(parent.as_str()))),
        "Moved file was removed"
    );
    let canonical_title: String = sqlx::query("SELECT title FROM canonical_packs WHERE id=$1")
        .bind(&pack)
        .fetch_one(&s.db)
        .await?
        .get("title");
    // Update existing catalog projections without changing sample IDs, vault paths or manual fields.
    let rows = sqlx::query("SELECT sample_id FROM source_assets WHERE file_id=$1")
        .bind(file)
        .fetch_all(&s.db)
        .await?;
    for row in rows {
        let sample: String = row.get("sample_id");
        let mut tx = s.db.begin().await?;
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$2,'published',$3) ON CONFLICT(id) DO UPDATE SET title=excluded.title").bind(&pack).bind(&canonical_title).bind(crate::routes::now()).execute(&mut *tx).await?;
        sqlx::query("UPDATE samples SET pack_id=$1 WHERE id=$2")
            .bind(&pack)
            .bind(&sample)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE asset_registry SET pack_id=$1 WHERE id=$2")
            .bind(&pack)
            .bind(&sample)
            .execute(&mut *tx)
            .await?;
        for table in ["asset_metadata_base", "asset_metadata_effective"] {
            if let Some(row) =
                sqlx::query(&format!("SELECT payload FROM {table} WHERE asset_id=$1"))
                    .bind(&sample)
                    .fetch_optional(&mut *tx)
                    .await?
            {
                let mut v: Value = serde_json::from_str(&row.get::<String, _>("payload"))?;
                v["packId"] = json!(pack);
                v["pack"] = json!(canonical_title);
                v["packSeriesId"] = json!(pack);
                v["packSeriesName"] = json!(canonical_title);
                v["folderPath"] = json!(path.rsplit_once('/').map(|(p, _)| p).unwrap_or(""));
                sqlx::query(&format!("UPDATE {table} SET payload=$1 WHERE asset_id=$2"))
                    .bind(v.to_string())
                    .bind(&sample)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        crate::sources::event_tx(&mut tx, &sample, "upsert").await?;
        tx.commit().await?;
    }
    sqlx::query("UPDATE canonical_pack_files SET state='complete',error='',pack_id=$2,path=$3 WHERE file_id=$1")
        .bind(file).bind(&pack).bind(&path)
        .execute(&s.db)
        .await?;
    Ok(())
}
pub async fn reconcile(s: &AppState) -> Result<()> {
    organize(s, &mut CatalogWatch::default()).await
}
async fn organize(s: &AppState, watch: &mut CatalogWatch) -> Result<()> {
    if !crate::sources::Sources::configured(s) {
        return Ok(());
    }
    let rows=sqlx::query("SELECT e.drive_file_id AS file_id,j.name AS title,e.path FROM drive_archive_entries e JOIN drive_archive_jobs j ON j.id=e.job_id WHERE j.state='complete' AND e.state='verified' UNION ALL SELECT o.drive_id AS file_id,p.title,o.path FROM sampledrive_outputs o JOIN sampledrive_jobs j ON j.id=o.job_id JOIN sampledrive_packs p ON p.id=j.post_id WHERE j.state='complete' AND o.sha256!=''").fetch_all(&s.db).await?;
    if let Some(clock) = watch.changed(s).await? {
        reconcile_catalog(s).await?;
        watch.done(clock);
    }
    join_stray_packs(s).await?;
    let mut changed = false;
    for row in rows {
        let file: String = row.get("file_id");
        if sqlx::query(
            "SELECT file_id FROM canonical_pack_files WHERE file_id=$1 AND state='complete'",
        )
        .bind(&file)
        .fetch_optional(&s.db)
        .await?
        .is_some()
        {
            continue;
        }
        let title: String = row.get("title");
        let path: String = row.get("path");
        let siblings=sqlx::query("SELECT path FROM drive_archive_entries WHERE job_id IN(SELECT job_id FROM drive_archive_entries WHERE drive_file_id=$1) UNION ALL SELECT path FROM sampledrive_outputs WHERE job_id IN(SELECT job_id FROM sampledrive_outputs WHERE drive_id=$1) AND sha256!=''").bind(&file).fetch_all(&s.db).await?;
        let paths = siblings
            .iter()
            .map(|r| r.get::<String, _>("path"))
            .collect::<Vec<_>>();
        let layout = Layout::detect(&title, paths.iter().map(String::as_str));
        let main = layout.pack_title(&title, &path);
        match relocate(s, &file, &main, layout.normalized_path(&path)).await {
            Ok(()) => changed = true,
            Err(e) => {
                sqlx::query(
                    "UPDATE canonical_pack_files SET state='failed',error=$1 WHERE file_id=$2",
                )
                .bind(e.to_string())
                .bind(&file)
                .execute(&s.db)
                .await?;
                tracing::warn!(file=%file,error=%e,"Pack file relocation will retry");
            }
        }
    }
    cleanup_empty(s).await?;
    if changed {
        for root in s.sources.catalog.roots()? {
            s.sources.catalog.update_root(&root.id, "rescan")?;
        }
        s.sources.wake.notify_one();
    }
    Ok(())
}
async fn cleanup_empty(s: &AppState) -> Result<()> {
    let rows=sqlx::query("SELECT drive_id AS id FROM drive_extract_folders WHERE logical_key LIKE 'job:%' AND EXISTS(SELECT 1 FROM drive_archive_jobs j WHERE j.state='complete' AND logical_key LIKE 'job:' || j.id || '%') UNION ALL SELECT o.drive_id AS id FROM sampledrive_outputs o JOIN sampledrive_jobs j ON j.id=o.job_id WHERE j.state='complete' AND o.sha256='' AND (o.path='' OR o.path LIKE '%/')").fetch_all(&s.db).await?;
    for row in rows.iter().rev() {
        let id: String = row.get("id");
        let response = s
            .http
            .get(format!("{}/files/{id}", s.sources.api()))
            .query(&[("fields", "id,mimeType,trashed,appProperties")])
            .bearer_auth(s.sources.token(s).await?)
            .send()
            .await?;
        if !response.status().is_success() {
            continue;
        }
        let v: Value = response.json().await?;
        if v["trashed"] == true
            || v["mimeType"] != "application/vnd.google-apps.folder"
            || !matches!(
                crate::drive_extract::app_mark(&v),
                Some("extract" | "sampledrive")
            )
        {
            continue;
        }
        let children = s
            .sources
            .get(
                s,
                "files",
                &[
                    ("q", format!("'{id}' in parents and trashed=false")),
                    ("fields", "files(id),nextPageToken".into()),
                    ("pageSize", "1".into()),
                ],
            )
            .await?;
        if children["files"].as_array().is_some_and(|a| a.is_empty())
            && children.get("nextPageToken").is_none()
        {
            s.http
                .patch(format!("{}/files/{id}", s.sources.api()))
                .bearer_auth(s.sources.token(s).await?)
                .json(&json!({"trashed":true}))
                .send()
                .await?
                .error_for_status()?;
        }
    }
    Ok(())
}
pub fn start(s: AppState) {
    tokio::spawn(async move {
        let mut watch = CatalogWatch::default();
        loop {
            // Metadata import takes priority over a full catalog organization pass.
            // This reads the durable local queue and does not consume a DB slot.
            let importing=(||->Result<bool>{
                Ok(s.sources.catalog.library.connect()?.query_row("SELECT EXISTS(SELECT 1 FROM drive_publications p JOIN drive_watches w ON w.id=p.root_id WHERE w.enabled=1 AND w.removed=0)",[],|r|r.get(0))?)
            })().unwrap_or(true);
            if importing {tokio::time::sleep(std::time::Duration::from_secs(2)).await;continue;}
            if let Err(e) = organize(&s, &mut watch).await {
                let _ = s
                    .sources
                    .catalog
                    .library
                    .set_value("pack_organization_error", &e.to_string());
                tracing::warn!(error=%e,"Pack organization will retry");
            } else {
                let _ = s
                    .sources
                    .catalog
                    .library
                    .set_value("pack_organization_error", "");
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
}

pub async fn resolve(s: &AppState, id: &str) -> Result<String> {
    let mut current = id.to_owned();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..16 {
        ensure!(seen.insert(current.clone()), "Pack alias cycle");
        match sqlx::query("SELECT target_id FROM canonical_pack_aliases WHERE alias_id=$1")
            .bind(&current)
            .fetch_optional(&s.db)
            .await?
        {
            Some(r) => current = r.get("target_id"),
            None => return Ok(current),
        }
    }
    anyhow::bail!("Pack aliases are too deep")
}
pub async fn list(
    axum::extract::State(s): axum::extract::State<AppState>,
    _owner: crate::rbac::Staff<crate::rbac::perm::Read>,
) -> crate::error::ApiResult<axum::Json<Value>> {
    let rows=sqlx::query("SELECT id,title FROM packs WHERE status='published' AND EXISTS(SELECT 1 FROM samples WHERE pack_id=packs.id AND status='published') ORDER BY title").fetch_all(&s.db).await?;
    let pending: i64 =
        sqlx::query("SELECT COUNT(*) AS n FROM canonical_pack_files WHERE state!='complete'")
            .fetch_one(&s.db)
            .await?
            .get("n");
    let error = s
        .sources
        .catalog
        .library
        .get_value("pack_organization_error")?
        .unwrap_or_default();
    Ok(axum::Json(
        json!({"error":error,"packs":rows.iter().map(|r|json!({"id":r.get::<String,_>("id"),"title":r.get::<String,_>("title")})).collect::<Vec<_>>(),"pending":pending}),
    ))
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Merge {
    source_id: String,
    target_id: String,
}
pub async fn merge(
    axum::extract::State(s): axum::extract::State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    axum::Json(input): axum::Json<Merge>,
) -> crate::error::ApiResult<axum::Json<Value>> {
    use crate::error::ApiError;
    let target = resolve(&s, &input.target_id).await?;
    if target == input.source_id {
        return Err(ApiError::bad("Choose two different packs"));
    }
    let row = sqlx::query("SELECT title FROM packs WHERE id=$1")
        .bind(&target)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let title: String = row.get("title");
    if sqlx::query("SELECT id FROM packs WHERE id=$1")
        .bind(&input.source_id)
        .fetch_optional(&s.db)
        .await?
        .is_none()
    {
        return Err(ApiError::not_found());
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO canonical_packs(id,title) VALUES($1,$2) ON CONFLICT(id) DO NOTHING")
        .bind(&target)
        .bind(&title)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO canonical_pack_aliases(alias_id,target_id) VALUES($1,$2) ON CONFLICT(alias_id) DO UPDATE SET target_id=excluded.target_id").bind(&input.source_id).bind(&target).execute(&mut *tx).await?;
    let rows = sqlx::query("SELECT id FROM samples WHERE pack_id=$1")
        .bind(&input.source_id)
        .fetch_all(&mut *tx)
        .await?;
    sqlx::query("UPDATE canonical_pack_files SET pack_id=$1,state='pending' WHERE pack_id=$2")
        .bind(&target)
        .bind(&input.source_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE samples SET pack_id=$1 WHERE pack_id=$2")
        .bind(&target)
        .bind(&input.source_id)
        .execute(&mut *tx)
        .await?;
    move_files_tx(&mut tx, &input.source_id, &target).await?;
    for row in rows {
        let id: String = row.get("id");
        for table in ["asset_metadata_base", "asset_metadata_effective"] {
            if let Some(row) =
                sqlx::query(&format!("SELECT payload FROM {table} WHERE asset_id=$1"))
                    .bind(&id)
                    .fetch_optional(&mut *tx)
                    .await?
            {
                let mut v: Value = serde_json::from_str(&row.get::<String, _>("payload"))
                    .map_err(anyhow::Error::from)?;
                v["packId"] = json!(target);
                v["pack"] = json!(title);
                v["packSeriesId"] = json!(target);
                v["packSeriesName"] = json!(title);
                sqlx::query(&format!("UPDATE {table} SET payload=$1 WHERE asset_id=$2"))
                    .bind(v.to_string())
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        crate::sources::event_tx(&mut tx, &id, "upsert").await?;
    }
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "packs.merge",
        &input.source_id,
        json!({"packId":input.source_id}),
        json!({"packId":target}),
        "Owner merged pack identities; original files retained",
    )
    .await?;
    tx.commit().await?;
    Ok(axum::Json(json!({"ok":true})))
}

/// Points a pack's presets, extra files and registry rows at `target`.
/// Samples move separately: each one also needs its metadata and a catalog event.
async fn move_files_tx(tx: &mut sqlx::Transaction<'_, sqlx::Any>, source: &str, target: &str) -> Result<()> {
    for table in ["presets", "catalog_extras", "asset_registry"] {
        sqlx::query(&format!("UPDATE {table} SET pack_id=$1 WHERE pack_id=$2"))
            .bind(target)
            .bind(source)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

/// Files of each top-level Drive folder (an upload), keyed by the folder's
/// pack id as stored for sounds and presets: sha256 of `drive:<root>:<folder>`.
/// Everything below one top-level folder is one pack, whatever its subfolders.
fn drive_folders(s: &AppState) -> Result<std::collections::HashMap<String, Vec<String>>> {
    let db = s.sources.catalog.library.connect()?;
    let mut statement = db.prepare(
        "SELECT pack_id,file_id FROM drive_nodes WHERE removed=0 AND pack_id LIKE 'drive:%' AND json_extract(payload,'$.mimeType')!='application/vnd.google-apps.folder'",
    )?;
    let mut out: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for row in statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (folder, file) = row?;
        out.entry(hex::encode(Sha256::digest(folder.as_bytes()))).or_default().push(file);
    }
    Ok(out)
}

/// The packs that hold the published sounds of these Drive files.
async fn sound_packs_of(s: &AppState, files: &[String]) -> Result<std::collections::HashSet<String>> {
    let mut packs = std::collections::HashSet::new();
    for chunk in files.chunks(500) {
        let mut q = sqlx::QueryBuilder::<sqlx::Any>::new(
            "SELECT DISTINCT s.pack_id FROM source_assets a JOIN samples s ON s.id=a.sample_id WHERE s.status='published' AND a.file_id IN (",
        );
        {
            let mut sep = q.separated(",");
            for file in chunk {
                sep.push_bind(file.clone());
            }
        }
        q.push(")");
        for row in crate::catalog_ingest::fetch_batch(&mut q, &s.db).await? {
            packs.insert(row.get::<String, _>("pack_id"));
        }
    }
    Ok(packs)
}

/// Where an upload's presets and extra files belong: the one pack that holds
/// the sounds of the same top-level Drive folder (`drive_pack` is the
/// folder's `drive:<root>:<folder>` id). None until a sound has arrived, or
/// when the folder's sounds sit in more than one pack.
pub async fn folder_home(s: &AppState, drive_pack: &str) -> Result<Option<String>> {
    let key = hex::encode(Sha256::digest(drive_pack.as_bytes()));
    let files = {
        let s = s.clone();
        tokio::task::spawn_blocking(move || drive_folders(&s).map(|mut all| all.remove(&key).unwrap_or_default())).await??
    };
    if files.is_empty() {
        return Ok(None);
    }
    let packs = sound_packs_of(s, &files).await?;
    Ok((packs.len() == 1).then(|| packs.into_iter().next()).flatten())
}

/// One upload made two packs when its presets (.fst) or extra files arrived
/// under the folder's own pack id while its sounds went to the pack named
/// after it (or the other way round, depending on which came first).
///
/// The rule is the Drive layout: everything below one top-level folder is one
/// pack. A pack with no sounds whose files come from a folder whose sounds
/// all sit in one other pack joins that pack. Packs that did not come from a
/// Drive folder fall back to the name: exactly one pack with sounds under the
/// same name. Presets and files move, the id becomes an alias so later
/// arrivals follow, and nothing is deleted.
pub async fn join_stray_packs(s: &AppState) -> Result<usize> {
    let strays = sqlx::query(
        "SELECT p.id,p.title FROM packs p
         WHERE NOT EXISTS(SELECT 1 FROM samples x WHERE x.pack_id=p.id)
           AND NOT EXISTS(SELECT 1 FROM canonical_pack_aliases a WHERE a.target_id=p.id)
           AND (EXISTS(SELECT 1 FROM presets r WHERE r.pack_id=p.id) OR EXISTS(SELECT 1 FROM catalog_extras e WHERE e.pack_id=p.id))",
    )
    .fetch_all(&s.db)
    .await?;
    if strays.is_empty() {
        return Ok(0);
    }
    let homes = sqlx::query("SELECT p.id,p.title FROM packs p WHERE EXISTS(SELECT 1 FROM samples x WHERE x.pack_id=p.id AND x.status='published')")
        .fetch_all(&s.db)
        .await?;
    let mut by_name: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
    for row in &homes {
        let key = Layout::canonical(&row.get::<String, _>("title")).key;
        if !key.is_empty() {
            by_name.entry(key).or_default().push(row.get("id"));
        }
    }
    let folders = {
        let s = s.clone();
        tokio::task::spawn_blocking(move || drive_folders(&s)).await?.unwrap_or_else(|error| {
            tracing::warn!(%error, "Drive folders unavailable; joining packs by name only");
            Default::default()
        })
    };
    let mut joined = 0;
    for row in strays {
        let stray: String = row.get("id");
        let title: String = row.get("title");
        let by_folder = match folders.get(&stray) {
            Some(files) => {
                let packs = sound_packs_of(s, files).await?;
                (packs.len() == 1).then(|| packs.into_iter().next()).flatten()
            }
            None => None,
        };
        let key = Layout::canonical(&title).key;
        let by_title = match by_name.get(&key).map(Vec::as_slice) {
            Some([home]) => Some(home.clone()),
            // Two packs with sounds under one name: the team must choose.
            _ => None,
        };
        let Some(home) = by_folder.or(by_title) else { continue };
        let home = &home;
        if *home == stray {
            continue;
        }
        let mut tx = s.db.begin().await?;
        sqlx::query("INSERT INTO canonical_pack_aliases(alias_id,target_id) VALUES($1,$2) ON CONFLICT(alias_id) DO UPDATE SET target_id=excluded.target_id")
            .bind(&stray)
            .bind(home)
            .execute(&mut *tx)
            .await?;
        move_files_tx(&mut tx, &stray, home).await?;
        sqlx::query("UPDATE canonical_pack_files SET pack_id=$1 WHERE pack_id=$2").bind(home).bind(&stray).execute(&mut *tx).await?;
        crate::metadata::audit_tx(
            &mut tx,
            "system",
            "packs.join",
            &stray,
            json!({"packId": stray}),
            json!({"packId": home}),
            "Presets and files of one upload joined its sounds' pack",
        )
        .await?;
        tx.commit().await?;
        tracing::info!(%stray, %home, %title, "joined a pack split by arrival order");
        joined += 1;
    }
    Ok(joined)
}

/// Repair legacy catalog projections in bounded transactions; no media or IDs change.
pub async fn reconcile_catalog(s: &AppState) -> Result<usize> {
    // Reconciliation needs only paths and pack identities. Never transfer every
    // waveform/analysis payload merely to decide whether a pack needs repair, and
    // never parse them all: that alone outlasts what one statement may take. The
    // folder is read below, for the sounds it matters to.
    let (folder_path,source)=if s.config.database_url.starts_with("sqlite:") {
        ("CAST(json_extract(payload,'$.folderPath') AS TEXT)", "json_object('archive',json_extract(a.payload,'$.archive'),'entry',json_extract(a.payload,'$.entry'))")
    } else {
        ("payload::json->>'folderPath'","CAST(json_build_object('archive',a.payload::json->'archive','entry',a.payload::json->'entry') AS TEXT)")
    };
    let rows=sqlx::query(&format!("SELECT s.id,s.pack_id,p.title,{source} AS source FROM samples s JOIN packs p ON p.id=s.pack_id JOIN source_assets a ON a.sample_id=s.id JOIN asset_metadata_base b ON b.asset_id=s.id WHERE s.status='published'")).fetch_all(&s.db).await?;
    let registered = sqlx::query("SELECT id FROM canonical_packs")
        .fetch_all(&s.db)
        .await?
        .into_iter()
        .map(|r| r.get::<String, _>("id"))
        .collect::<std::collections::HashSet<_>>();
    let manual_names=sqlx::query("SELECT logical_key FROM metadata_overrides WHERE field='name' AND logical_key LIKE 'pack:%'").fetch_all(&s.db).await?.into_iter().map(|r|r.get::<String,_>("logical_key").trim_start_matches("pack:").to_owned()).collect::<std::collections::HashSet<_>>();
    let mut paths = std::collections::HashMap::<String, Vec<String>>::new();
    for r in &rows {
        let v: Value = serde_json::from_str(&r.get::<String, _>("source"))?;
        if let (Some(archive), Some(path)) = (v["archive"].as_str(), v["entry"].as_str()) {
            paths.entry(archive.into()).or_default().push(path.into());
        }
    }
    let extras = if crate::production::enabled(s) {
        sqlx::query("SELECT id,file_id,entry_path,pack_id,folder_path,filename,plugin FROM catalog_extras WHERE status='published' AND entry_path<>''")
            .fetch_all(&s.db).await?
    } else {
        Vec::new()
    };
    for row in &extras {
        paths.entry(row.get("file_id")).or_default().push(row.get("entry_path"));
    }
    // A directory layout is shared by every member. Rebuilding it per sample
    // made reconciliation quadratic and occupied runtime threads during import.
    let mut layouts=std::collections::HashMap::new();
    let mut parents = std::collections::HashMap::new();
    for (archive,entries) in &paths {
        if let Ok((root,file,_))=s.sources.catalog.resource(archive){
            let layout = Layout::detect(&file.name,entries.iter().map(String::as_str));
            if let Some(parent) = archive_parent(&s.sources.catalog, &root, &file, &layout)? {
                let computed = hex::encode(Sha256::digest(parent.identity.as_bytes()));
                let pack = resolve(s, &computed).await?;
                let name: Option<String> = sqlx::query_scalar("SELECT title FROM packs WHERE id=$1")
                    .bind(&pack).fetch_optional(&s.db).await?;
                let name = name.unwrap_or_else(|| parent.title.clone());
                parents.insert(archive.clone(), (parent, pack, name));
            }
            layouts.insert(archive.clone(),(file.name.clone(),layout));
        }
    }
    let mut identities=std::collections::HashMap::new();
    // Sounds that may have to move, with the folder their archive gives them.
    let mut unsettled = Vec::new();
    for r in &rows {
        let source: Value = serde_json::from_str(&r.get::<String, _>("source"))?;
        let old_pack: String = r.get("pack_id");
        let mut title = r.get::<String, _>("title");
        let mut folder = None;
        let mut nested = None;
        if let (Some(archive), Some(entry)) = (source["archive"].as_str(), source["entry"].as_str())
        {
            if let Some((filename,layout)) = layouts.get(archive) {
                let normalized = layout.normalized_path(entry);
                if let Some((parent, pack, name)) = parents.get(archive) {
                    folder = Some(parent.member_folder(normalized));
                    nested = Some((pack.clone(), name.clone(), String::new()));
                } else {
                    if !manual_names.contains(&old_pack) {
                        title = layout.pack_title(filename, entry);
                    }
                    folder = Some(normalized.rsplit_once('/').map(|(p, _)| p).unwrap_or("").to_owned());
                }
            }
        }
        let is_nested = nested.is_some();
        let (pack, name, product) = nested.unwrap_or_else(|| identities.entry(title.clone()).or_insert_with(||identity(&title)).clone());
        if manual_names.contains(&old_pack) && old_pack != pack
            || !is_nested && registered.contains(&old_pack) && (old_pack == pack || manual_names.contains(&old_pack)) {
            continue;
        }
        unsettled.push((r.get::<String, _>("id"), pack, name, product, folder, old_pack, is_nested));
    }
    let mut updates = Vec::new();
    let mut packs = std::collections::BTreeMap::new();
    for batch in unsettled.chunks(500) {
        let mut q = sqlx::QueryBuilder::<sqlx::Any>::new(format!(
            "SELECT asset_id,{folder_path} AS folder FROM asset_metadata_base WHERE asset_id IN ("
        ));
        {
            let mut sep = q.separated(",");
            for sound in batch {
                sep.push_bind(sound.0.clone());
            }
        }
        q.push(")");
        let mut folders = std::collections::HashMap::new();
        for r in crate::catalog_ingest::fetch_batch(&mut q, &s.db).await? {
            folders.insert(r.get::<String, _>("asset_id"), r.get::<Option<String>, _>("folder").unwrap_or_default());
        }
        for (id, pack, name, product, folder, old_pack, is_nested) in batch {
            // Gone since the list was read.
            let Some(current) = folders.get(id) else { continue };
            let mut folder = folder.as_ref().unwrap_or(current).clone();
            if *is_nested && old_pack == pack && folder == *current {
                continue;
            }
            if !product.is_empty() && folder.split('/').next() != Some(product.as_str()) {
                folder = if folder.is_empty() {
                    product.clone()
                } else {
                    format!("{product}/{folder}")
                };
            }
            // Store a patch; merge it into both complete payloads atomically below.
            let patch = json!({
                "packId": pack,
                "pack": name,
                "packSeriesId": pack,
                "packSeriesName": name,
                "packProduct": product,
                "folderPath": folder,
            })
            .to_string();
            packs.insert(pack.clone(), name.clone());
            updates.push((id.clone(), pack.clone(), patch.clone(), patch, old_pack.clone(), *is_nested));
        }
    }
    for batch in updates.chunks(100) {
        let mut tx = if s.config.database_url.starts_with("sqlite:") {
            s.db.begin_with("BEGIN IMMEDIATE").await?
        } else {
            s.db.begin().await?
        };
        let mut q = sqlx::QueryBuilder::<sqlx::Any>::new("INSERT INTO canonical_packs(id,title) ");
        q.push_values(
            batch.iter().map(|r| (&r.1, &packs[&r.1])),
            |mut b, (id, name)| {
                b.push_bind(id).push_bind(name);
            },
        );
        q.push(" ON CONFLICT(id) DO NOTHING");
        execute_batch(&mut q, &mut tx).await?;
        let mut q =
            sqlx::QueryBuilder::<sqlx::Any>::new("INSERT INTO packs(id,title,status,created_at) ");
        q.push_values(
            batch.iter().map(|r| (&r.1, &packs[&r.1])),
            |mut b, (id, name)| {
                b.push_bind(id)
                    .push_bind(name)
                    .push_bind("published")
                    .push_bind(crate::routes::now());
            },
        );
        q.push(" ON CONFLICT(id) DO NOTHING");
        execute_batch(&mut q, &mut tx).await?;
        for table in [
            "samples",
            "asset_registry",
            "asset_metadata_base",
            "asset_metadata_effective",
        ] {
            let metadata = table.starts_with("asset_metadata");
            let key = if metadata { "asset_id" } else { "id" };
            let field = if metadata { "payload" } else { "pack_id" };
            let mut q = sqlx::QueryBuilder::<sqlx::Any>::new("WITH updates(asset,value) AS (");
            q.push_values(batch, |mut b, r| {
                b.push_bind(&r.0)
                    .push_bind(if table == "asset_metadata_base" {
                        &r.2
                    } else if table == "asset_metadata_effective" {
                        &r.3
                    } else {
                        &r.1
                    });
            });
            let value = if metadata {
                if s.config.database_url.starts_with("sqlite:") {format!("json_patch({table}.payload,(SELECT value FROM updates WHERE asset={table}.{key}))")}
                else {format!("CAST(({table}.payload::jsonb || (SELECT value FROM updates WHERE asset={table}.{key})::jsonb) AS TEXT)")}
            } else {format!("(SELECT value FROM updates WHERE asset={table}.{key})")};
            q.push(format!(") UPDATE {table} SET {field}={value} WHERE {key} IN(SELECT asset FROM updates)"));
            execute_batch(&mut q, &mut tx).await?;
        }
        let candidates = batch
            .iter()
            // A ZIP title may be used by an unrelated root archive. Reparent
            // individual members without creating a global alias for that title.
            .filter(|r| !r.5 && r.1 != r.4 && updates.iter().filter(|v| v.4 == r.4).all(|v| !v.5 && v.1 == r.1))
            .map(|r| (&r.4, &r.1))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut aliases = Vec::new();
        for (old, new) in candidates {
            let remaining: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM samples WHERE pack_id=$1) + (SELECT count(*) FROM presets WHERE pack_id=$1)")
                .bind(old).fetch_one(&mut *tx).await?;
            if remaining != 0 { continue; }
            if crate::production::enabled(s) {
                let extras: i64 = sqlx::query_scalar("SELECT count(*) FROM catalog_extras WHERE pack_id=$1")
                    .bind(old).fetch_one(&mut *tx).await?;
                if extras != 0 { continue; }
            }
            aliases.push((old, new));
            sqlx::query("INSERT INTO pack_source_exclusions(pack_id,root_id,file_id) SELECT $1,root_id,file_id FROM pack_source_exclusions WHERE pack_id=$2 ON CONFLICT DO NOTHING").bind(new).bind(old).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM pack_source_exclusions WHERE pack_id=$1")
                .bind(old)
                .execute(&mut *tx)
                .await?;

            sqlx::query("INSERT INTO pack_lifecycle(pack_id,state,updated_at) SELECT $1,state,updated_at FROM pack_lifecycle WHERE pack_id=$2 ON CONFLICT(pack_id) DO NOTHING").bind(new).bind(old).execute(&mut *tx).await?;
            sqlx::query("UPDATE packs SET status='draft' WHERE id=$1 AND EXISTS(SELECT 1 FROM pack_lifecycle WHERE pack_id=$1 AND state!='published')").bind(new).execute(&mut *tx).await?;
        }
        if !aliases.is_empty() {
            let mut q = sqlx::QueryBuilder::<sqlx::Any>::new(
                "INSERT INTO canonical_pack_aliases(alias_id,target_id) ",
            );
            q.push_values(aliases, |mut b, (old, new)| {
                b.push_bind(old).push_bind(new);
            });
            q.push(" ON CONFLICT(alias_id) DO NOTHING");
            execute_batch(&mut q, &mut tx).await?;
        }
        let end: i64 = sqlx::query_scalar(
            "UPDATE catalog_clock SET value=value+$1 WHERE id=1 RETURNING value",
        )
        .bind(batch.len() as i64)
        .fetch_one(&mut *tx)
        .await?;
        let mut q = sqlx::QueryBuilder::<sqlx::Any>::new(
            "INSERT INTO catalog_events(id,sample_id,action) ",
        );
        q.push_values(batch.iter().enumerate(), |mut b, (i, r)| {
            b.push_bind(format!("{:020}", end - batch.len() as i64 + i as i64 + 1))
                .push_bind(&r.0)
                .push_bind("upsert");
        });
        execute_batch(&mut q, &mut tx).await?;
        tx.commit().await?;
    }
    let mut extras_updated = 0;
    for row in extras {
        let archive: String = row.get("file_id");
        let (Some((parent, pack, name)), Some((_, layout))) = (parents.get(&archive), layouts.get(&archive)) else { continue; };
        let entry: String = row.get("entry_path");
        let folder = parent.member_folder(layout.normalized_path(&entry));
        let from: String = row.get("pack_id");
        if from == *pack && folder == row.get::<String,_>("folder_path")
            || from != *pack && manual_names.contains(&from) { continue; }
        let filename: String = row.get("filename");
        let plugin: String = row.get("plugin");
        let mut tx = s.db.begin().await?;
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$2,'published',$3) ON CONFLICT(id) DO NOTHING")
            .bind(pack).bind(name).bind(crate::routes::now()).execute(&mut *tx).await?;
        extras_updated += sqlx::query("UPDATE catalog_extras SET pack_id=$1,folder_path=$2,search_text=$3 WHERE id=$4 AND pack_id=$5 AND status='published'")
            .bind(pack).bind(&folder).bind(format!("{filename} {folder} {name} {plugin}").to_lowercase())
            .bind(row.get::<String,_>("id")).bind(from).execute(&mut *tx).await?.rows_affected() as usize;
        tx.commit().await?;
    }
    Ok(updates.len() + extras_updated)
}

// AnyArguments uses '?' placeholders; use numbered parameters for PostgreSQL and SQLite.
pub(crate) async fn execute_batch(
    q: &mut sqlx::QueryBuilder<'_, sqlx::Any>,
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
) -> Result<()> {
    use sqlx::Execute;
    let mut query = q.build();
    let parts = query.sql().split('?').collect::<Vec<_>>();
    let mut sql = parts[0].to_owned();
    for (i, part) in parts.iter().skip(1).enumerate() {
        sql.push_str(&format!("${}", i + 1));
        sql.push_str(part);
    }
    let args = query
        .take_arguments()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .context("Missing batch arguments")?;
    sqlx::query_with::<sqlx::Any, _>(&sql, args)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
