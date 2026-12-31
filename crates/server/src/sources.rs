//! Owner-managed Google Drive sources. Customers receive metadata and signed media only.
use crate::{
    auth::User,
    error::{ApiError, ApiResult},
    routes, AppState,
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
    audio,
    cloud::{content_version, parse_folder, Catalog, DriveFile, WatchRoot},
    library::hash_file,
    Library, LibraryConfig, Sample,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::{Mutex, Notify},
};
const CATALOG_REVISION_INTERVAL: Duration = Duration::from_secs(5);
pub(crate) const SOURCE_FILE_BATCH: usize = 128;

pub(crate) fn file_parameters(first: usize, count: usize) -> String {
    (first..first + count)
        .map(|position| format!("${position}"))
        .collect::<Vec<_>>()
        .join(",")
}
const API: &str = "https://www.googleapis.com/drive/v3";
pub(crate) const FIELDS: &str =
    "id,name,mimeType,parents,version,size,sha256Checksum,md5Checksum,modifiedTime,trashed,shortcutDetails";

#[derive(Debug)]
pub(crate) struct DriveReauthRequired;

impl std::fmt::Display for DriveReauthRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ask the owner to reconnect Google Drive.")
    }
}
impl std::error::Error for DriveReauthRequired {}

#[derive(Clone)]
struct CatalogRevision {
    expires_at: tokio::time::Instant,
    revision: Option<String>,
}

struct DriveToken {
    issued_at: Instant,
    value: String,
    revision: String,
}

pub struct Sources {
    pub catalog: Catalog,
    token: Mutex<Option<DriveToken>>,
    scan: Mutex<()>,
    pub(crate) ingestion:Mutex<()>,
    pub(crate) download: Mutex<()>,
    pub(crate) preview: Mutex<()>,
    pub(crate) publication: Mutex<()>,
    pub(crate) preview_slots: tokio::sync::Semaphore,
    pub(crate) archive_pages: crate::remote_audio::RangeCache,
    pub(crate) preview_keys:
        std::sync::Mutex<std::collections::HashMap<String, std::sync::Weak<Mutex<()>>>>,
    pub(crate) leases: crate::source_delivery::Leases,
    pub wake: Notify,
    catalog_revision: Mutex<Option<CatalogRevision>>,
    signing_key: String,
    #[cfg(test)]
    pub(crate) catalog_revision_reads: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    test_api: std::sync::RwLock<Option<String>>,
}
impl Sources {
    /// Local durable state only; background work must not contend with publication.
    pub(crate) fn publication_pending(&self)->bool {
        (||->Result<bool>{Ok(self.catalog.library.connect()?.query_row("SELECT EXISTS(SELECT 1 FROM drive_publications p JOIN drive_watches w ON w.id=p.root_id WHERE w.enabled=1 AND w.removed=0)",[],|r|r.get(0))?)})().unwrap_or(true)
    }
    pub fn new(config: &crate::config::Config) -> Result<Self> {
        let library = Library::open(LibraryConfig {
            data_dir: config.cloud_data_dir.join("catalog"),
            music_dir: config.cloud_data_dir.join("assets"),
            min_free_bytes: if cfg!(test) {
                0
            } else {
                10 * 1024 * 1024 * 1024
            },
        })?;
        let catalog=Catalog::new(library)?;
        crate::drive_scan::schema(&catalog.library)?;
        Ok(Self {
            catalog,
            token: Mutex::new(None),
            scan: Mutex::new(()),
            ingestion:Mutex::new(()),
            download: Mutex::new(()),
            preview: Mutex::new(()),
            publication: Mutex::new(()),
            preview_slots: tokio::sync::Semaphore::new(2),
            archive_pages: Default::default(),
            preview_keys: Default::default(),
            leases: Default::default(),
            wake: Notify::new(),
            catalog_revision: Mutex::new(None),
            signing_key: uuid::Uuid::new_v4().to_string(),
            #[cfg(test)]
            catalog_revision_reads: Default::default(),
            #[cfg(test)]
            test_api: std::sync::RwLock::new(None),
        })
    }
    pub(crate) fn api(&self) -> String {
        #[cfg(test)]
        if let Some(url) = self.test_api.read().unwrap().as_ref() {
            return url.clone();
        }
        API.into()
    }
    #[cfg(test)]
    pub(crate) async fn set_test_drive(&self, url: String) {
        *self.test_api.write().unwrap() = Some(url);
    }
    pub fn configured(s: &AppState) -> bool {
        crate::connections::connected(&s.config)
    }
    pub(crate) async fn invalidate_token(&self) {
        *self.token.lock().await = None;
    }
    pub(crate) async fn token(&self, s: &AppState) -> Result<String> {
        ensure!(Self::configured(s), DriveReauthRequired);
        #[cfg(test)]
        if self.test_api.read().unwrap().is_some() {
            return Ok("fixture-drive-token".into());
        }
        let mut guard = self.token.lock().await;
        ensure!(!crate::connections::rejected(&s.config)?, DriveReauthRequired);
        let revision = crate::connections::credential_revision(&s.config)?;
        if let Some(cached) = guard.as_ref() {
            if cached.revision == revision && cached.issued_at.elapsed() < Duration::from_secs(3000) {
                return Ok(cached.value.clone());
            }
        }
        let refresh_token = crate::connections::refresh_token(&s.config)?;
        let (client_id, client_secret) = crate::connections::client(&s.config)?;
        let response = s
            .http
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("client_id", &client_id),
                ("client_secret", &client_secret),
                ("refresh_token", &refresh_token),
                ("grant_type", &"refresh_token".to_owned()),
            ])
            .send()
            .await?;
        if response.status() == reqwest::StatusCode::BAD_REQUEST {
            let value: Value = response.json().await?;
            if value["error"] == "invalid_grant" {
                crate::connections::reject(&s.config, &revision)?;
                return Err(DriveReauthRequired.into());
            }
            anyhow::bail!("Drive rejected the OAuth refresh request");
        }
        let v: Value = response.error_for_status()?.json().await?;
        ensure!(
            revision == crate::connections::credential_revision(&s.config)?,
            "Drive connection changed during refresh; retry"
        );
        crate::connections::rotated(&s.config, v["refresh_token"].as_str())?;
        let token = v["access_token"]
            .as_str()
            .context("Google did not return an access token")?
            .to_owned();
        *guard = Some(DriveToken {
            issued_at: Instant::now(),
            value: token.clone(),
            revision: crate::connections::credential_revision(&s.config)?,
        });
        Ok(token)
    }
    pub(crate) async fn get(
        &self,
        s: &AppState,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<Value> {
        Ok(s.http
            .get(format!("{}/{path}", self.api()))
            .query(query)
            .bearer_auth(self.token(s).await?)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
    pub(crate) async fn publish_file(
        &self,
        s: &AppState,
        root: &WatchRoot,
        file: &DriveFile,
        changed: bool,
    ) -> Result<()> {
        let id: String = self.catalog.library.connect()?.query_row(
            "SELECT sample_id FROM drive_nodes WHERE root_id=?1 AND file_id=?2",
            rusqlite::params![root.id, file.id],
            |r| r.get(0),
        )?;
        let sample = self.catalog.library.record(&id)?.sample;
        let pack: String = self.catalog.library.connect()?.query_row(
            "SELECT pack_id FROM drive_nodes WHERE root_id=?1 AND file_id=?2",
            rusqlite::params![root.id, file.id],
            |r| r.get(0),
        )?;
        self.publish_sample(
            s,
            root,
            &sample,
            &pack,
            &file.id,
            &serde_json::to_value(file)?,
            changed,
        )
        .await
    }
    pub(crate) async fn publish_sample(
        &self,
        s: &AppState,
        root: &WatchRoot,
        sample: &Sample,
        pack_identity: &str,
        file_id: &str,
        payload: &Value,
        changed: bool,
    ) -> Result<()> {
        if crate::management::excluded(s, &root.id, file_id).await? {
            return Ok(());
        }
        let _writer = if s.config.database_url.starts_with("sqlite:") {
            Some(self.publication.lock().await)
        } else {
            None
        };
        let canonical = sqlx::query("SELECT f.pack_id,f.path,p.title FROM canonical_pack_files f JOIN canonical_packs p ON p.id=f.pack_id WHERE f.file_id=$1").bind(file_id).fetch_optional(&s.db).await?;
        let mut title = if sample.pack_series_name.is_empty() {
            sample.pack.clone()
        } else {
            sample.pack_series_name.clone()
        };
        let from_archive = payload.get("archive").is_some();
        let existing = if from_archive {
            Default::default()
        } else {
            crate::pack_registry::pack_titles(
                s,
                [
                    hex::encode(Sha256::digest(pack_identity.as_bytes())),
                    crate::pack_registry::identity(&title).0,
                ],
            )
            .await?
        };
        let mut pack = crate::pack_registry::arriving_pack(&title, pack_identity, from_archive, &existing);
        if let Some(row) = &canonical {
            pack = row.get("pack_id");
            title = row.get("title");
        }
        if let Some(row) = sqlx::query(
            "SELECT value FROM metadata_overrides WHERE logical_key=$1 AND field='name'",
        )
        .bind(format!("pack:{pack}"))
        .fetch_optional(&s.db)
        .await?
        {
            if let Ok(value) = serde_json::from_str::<String>(&row.try_get::<String, _>("value")?) {
                title = value;
            }
        }
        let source_pack = pack.clone();
        pack = crate::pack_registry::resolve(s, &pack).await?;
        if pack != source_pack {
            if let Some(value) = sqlx::query_scalar::<_,String>("SELECT title FROM packs WHERE id=$1").bind(&pack).fetch_optional(&s.db).await? {title=value;}
        }
        if let Some(row) = sqlx::query("SELECT title FROM canonical_packs WHERE id=$1")
            .bind(&pack)
            .fetch_optional(&s.db)
            .await?
        {
            title = row.get("title");
        }
        let hash = payload["sha256Checksum"].as_str().unwrap_or("");
        let now = routes::now();
        let mut tx = if s.config.database_url.starts_with("sqlite:") {
            s.db.begin_with("BEGIN IMMEDIATE").await?
        } else {
            s.db.begin().await?
        };
        let previous=sqlx::query("SELECT s.name,s.filename,s.pack_id,s.status,p.title FROM samples s LEFT JOIN packs p ON p.id=s.pack_id WHERE s.id=$1").bind(&sample.id).fetch_optional(&mut *tx).await?;
        let changed = changed
            || previous.as_ref().is_none_or(|r| {
                r.try_get::<String, _>("status").ok().as_deref() != Some("published")
                    || r.try_get::<String, _>("name").ok().as_deref() != Some(sample.name.as_str())
                    || r.try_get::<String, _>("filename").ok().as_deref()
                        != Some(sample.filename.as_str())
                    || r.try_get::<String, _>("pack_id").ok().as_deref() != Some(pack.as_str())
                    || r.try_get::<String, _>("title").ok().as_deref() != Some(title.as_str())
            });
        let renamed_pack = sqlx::query("SELECT title FROM packs WHERE id=$1")
            .bind(&pack)
            .fetch_optional(&mut *tx)
            .await?
            .is_some_and(|r| {
                r.try_get::<String, _>("title").ok().as_deref() != Some(title.as_str())
            });
        if payload.get("archive").is_none() {
            let stale = sqlx::query("SELECT s.id FROM samples s JOIN source_assets a ON a.sample_id=s.id WHERE a.file_id=$1 AND s.id!=$2 AND s.status='published'").bind(file_id).bind(&sample.id).fetch_all(&mut *tx).await?;
            for row in stale {
                let old: String = row.try_get("id")?;
                sqlx::query("UPDATE samples SET status='draft' WHERE id=$1")
                    .bind(&old)
                    .execute(&mut *tx)
                    .await?;
                event_tx(&mut tx, &old, "remove").await?;
            }
        }
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$2,'published',$3) ON CONFLICT(id) DO UPDATE SET title=CASE WHEN EXISTS(SELECT 1 FROM metadata_overrides WHERE logical_key='pack:'||excluded.id AND field='name') THEN packs.title ELSE excluded.title END,status=COALESCE((SELECT CASE WHEN state='published' THEN 'published' ELSE 'draft' END FROM pack_lifecycle WHERE pack_id=excluded.id),'published')").bind(&pack).bind(title.clone()).bind(now).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO samples(id,pack_id,name,filename,instrument,genre,kind,bpm,audio_key,duration,sample_rate,channels,bytes,tags,waveform,sha256,rights_accepted,status,created_at,analysis_state) VALUES($1,$2,$3,$4,$5,$6,$7,CAST($8 AS DOUBLE PRECISION),$9,$10,$11,$12,$13,$14,$15,$16,1,'published',$17,$18) ON CONFLICT(id) DO UPDATE SET pack_id=excluded.pack_id,name=excluded.name,filename=excluded.filename,instrument=excluded.instrument,tags=excluded.tags,waveform=excluded.waveform,duration=excluded.duration,sample_rate=excluded.sample_rate,channels=excluded.channels,analysis_state=excluded.analysis_state,status='published'")
   .bind(&sample.id).bind(&pack).bind(&sample.name).bind(&sample.filename).bind(&sample.instrument).bind(&sample.genre).bind(&sample.kind).bind(crate::storage::optional_real(sample.bpm)).bind(&sample.key).bind(sample.duration).bind(sample.sample_rate as i64).bind(sample.channels as i64).bind(sample.bytes as i64).bind(json!(sample.tags).to_string()).bind(json!(sample.waveform).to_string()).bind(hash).bind(now).bind(&sample.analysis_state).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO source_assets(sample_id,root_id,file_id,payload) VALUES($1,$2,$3,$4) ON CONFLICT(sample_id) DO UPDATE SET root_id=excluded.root_id,file_id=excluded.file_id,payload=excluded.payload").bind(&sample.id).bind(&root.id).bind(file_id).bind(payload.to_string()).execute(&mut *tx).await?;
        if changed {
            event_tx(&mut tx, &sample.id, "upsert").await?;
        }
        if renamed_pack {
            let members =
                sqlx::query("SELECT id FROM samples WHERE pack_id=$1 AND status='published'")
                    .bind(&pack)
                    .fetch_all(&mut *tx)
                    .await?;
            for row in members {
                event_tx(&mut tx, &row.try_get::<String, _>("id")?, "upsert").await?;
            }
        }

        tx.commit().await?;
        let archive_origin = crate::drive_extract::origin(s, file_id).await?;
        let logical = if let Some(origin) = &archive_origin {
            origin["logicalKey"].as_str().unwrap_or("").to_owned()
        } else if let Some(entry) = payload["entry"].as_str() {
            format!("zip:{}:{file_id}:{entry}", root.id)
        } else {
            format!("drive:{}:{file_id}", root.id)
        };
        let version = payload["archiveVersion"].as_str().or_else(|| payload["version"].as_str()).unwrap_or("");
        sqlx::query("INSERT INTO asset_registry(id,asset_kind,logical_key,pack_id,root_id,file_id,version,created_at) VALUES($1,'sample',$2,$3,$4,$5,$6,$7) ON CONFLICT(id) DO UPDATE SET logical_key=excluded.logical_key,pack_id=excluded.pack_id,version=COALESCE(NULLIF(excluded.version,''),asset_registry.version)").bind(&sample.id).bind(logical).bind(&pack).bind(&root.id).bind(file_id).bind(version).bind(now).execute(&s.db).await?;
        let mut base = serde_json::to_value(sample)?;
        base["packId"] = json!(pack);
        base["pack"] = json!(title);
        base["packSeriesId"] = json!(pack);
        base["packSeriesName"] = json!(title);
        if let Some(row) = &canonical {
            let path: String = row.get("path");
            base["folderPath"] = json!(path.rsplit_once('/').map(|(p, _)| p).unwrap_or(""));
        }
        base["assetKind"] = json!("sample");
        if let Some(old) = sqlx::query("SELECT payload FROM asset_metadata_base WHERE asset_id=$1")
            .bind(&sample.id)
            .fetch_optional(&s.db)
            .await?
        {
            let old: Value = serde_json::from_str(&old.try_get::<String, _>("payload")?)?;
            for field in ["kind", "bpm", "key", "embeddedCoverAssetId"] {
                if let Some(v) = old.get(field) {
                    base[field] = v.clone();
                }
            }
        }
        if let Ok((_, file, _)) = self.catalog.resource(file_id) {
            base["categoryIds"] = json!(crate::metadata::auto_categories(&root.id, &file));
        }
        base["coverAssetId"] = Value::Null;
        let relative = payload["normalizedEntry"]
            .as_str()
            .or_else(|| payload["entry"].as_str())
            .or_else(|| {
                archive_origin
                    .as_ref()
                    .and_then(|v| v["entryPath"].as_str())
            })
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let prefix = format!("{}/", root.name);
                let parent = sample
                    .tags
                    .iter()
                    .find(|v| v.starts_with(&prefix))
                    .map(|v| v.trim_start_matches(&prefix))
                    .unwrap_or("");
                format!("{parent}/{}", sample.filename)
            });
        let classification = r9_cloud_library::taxonomy::classify(&relative);
        base["genre"] = json!(classification
            .genre
            .value
            .as_deref()
            .unwrap_or("Uncategorized"));
        base["instrument"] = json!(classification
            .instrument
            .value
            .as_deref()
            .unwrap_or("Other"));
        base["classification"] = serde_json::to_value(classification)?;
        if payload.get("archive").is_some() || archive_origin.is_some() {
            base["archiveProvenance"] = json!({"zipFileId":payload.get("archive").cloned().or_else(||archive_origin.as_ref().map(|v|v["zipFileId"].clone())),"entryPath":relative,"packFolder":payload.get("packFolder").cloned().or_else(||archive_origin.as_ref().and_then(|v|v.get("packFolder").cloned())),"attribution":"unassigned"});
        }
        let mut tags = vec![sample.instrument.clone()];
        for source in &sample.tags {
            if source == &root.name {
                continue;
            }
            let prefix = format!("{}/", root.name);
            for part in source.strip_prefix(&prefix).unwrap_or(source).split('/') {
                if !part.trim().is_empty()
                    && part != root.name
                    && !tags.iter().any(|t| t.eq_ignore_ascii_case(part))
                {
                    tags.push(part.to_owned());
                }
            }
        }
        tags.truncate(24);
        base["tags"] = json!(tags);
        if let Some(bpm) = r9_cloud_library::library::bpm_from_name(&sample.filename) {
            base["bpm"] = json!(bpm);
        }
        if let Some(key) = r9_cloud_library::library::key_from_name(&sample.filename) {
            base["key"] = json!(key);
        }
        // Source names/tags come from Drive; audio analysis remains from the selected-file pipeline.
        crate::metadata::record_base(s, &sample.id, &base).await?;
        crate::metadata::sync_sample_impl(s, &sample.id, false).await?;
        crate::catalog_audio::enqueue(s, &sample.id).await?;
        Ok(())
    }
    pub(crate) async fn hide_removed(&self, s: &AppState, root: &str) -> Result<()> {
        self.hide_removed_batch(s, root, None).await
    }

    async fn hide_removed_files(&self, s: &AppState, root: &str, files: &[String]) -> Result<()> {
        for batch in files.chunks(SOURCE_FILE_BATCH) {
            self.hide_removed_batch(s, root, Some(batch)).await?;
        }
        Ok(())
    }

    async fn hide_removed_batch(&self, s: &AppState, root: &str, files: Option<&[String]>) -> Result<()> {
        let archive_version = if s.config.database_url.starts_with("sqlite:") {
            "CAST(json_extract(a.payload,'$.archiveVersion') AS TEXT)"
        } else {
            "a.payload::jsonb->>'archiveVersion'"
        };
        let mut sql = format!("SELECT a.sample_id,a.file_id,{archive_version} AS archive_version FROM source_assets a JOIN samples p ON p.id=a.sample_id WHERE a.root_id=$1 AND p.status='published'");
        if let Some(files) = files {
            sql.push_str(&format!(" AND a.file_id IN ({})", file_parameters(2, files.len())));
        }
        let mut query = sqlx::query(&sql).bind(root);
        for id in files.into_iter().flatten() {
            query = query.bind(id);
        }
        let rows = query.fetch_all(&s.db).await?;
        let ids = {
            use rusqlite::OptionalExtension;
            let db = self.catalog.library.connect()?;
            let mut node = db.prepare("SELECT n.sample_id,n.payload FROM drive_nodes n JOIN drive_watches w ON w.id=n.root_id WHERE n.root_id=?1 AND n.file_id=?2 AND n.removed=0 AND w.removed=0")?;
            let mut active = std::collections::HashMap::new();
            let mut missing = Vec::new();
            for row in rows {
                let id: String = row.try_get("sample_id")?;
                let file: String = row.try_get("file_id")?;
                let archive: Option<String> = row.try_get("archive_version")?;
                if !active.contains_key(&file) {
                    let current = node.query_row(rusqlite::params![root, file], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?))).optional()?;
                    let current = current.map(|(sample, payload)| {
                        let version = serde_json::from_str::<DriveFile>(&payload).map(|file| content_version(&file))?;
                        Ok::<_, anyhow::Error>((sample, version))
                    }).transpose()?;
                    active.insert(file.clone(), current);
                }
                let present = active[&file].as_ref().is_some_and(|(sample, version)| match archive.as_ref() {
                    Some(archive) => archive == version,
                    None => sample.as_ref() == Some(&id),
                });
                if !present {
                    missing.push(id);
                }
            }
            missing
        };
        for id in ids {
            let mut tx = s.db.begin().await?;
            let changed =
                sqlx::query("UPDATE samples SET status='draft' WHERE id=$1 AND status='published'")
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?
                    .rows_affected();
            if changed > 0 {
                event_tx(&mut tx, &id, "remove").await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }
    pub async fn tick(&self, s: &AppState) -> Result<()> {
        let Ok(_guard) = self.scan.try_lock() else {
            return Ok(());
        };
        if !Self::configured(s) || crate::connections::rejected(&s.config)? {
            return Ok(());
        }
        let production = crate::production::enabled(s);
        if production { crate::production::prepare(s).await?; }
        let mut cursor = String::new();
        if !production {
            cursor = self
                .catalog
                .library
                .get_value("drive_changes_cursor")?
                .unwrap_or_default();
            if cursor.is_empty() {
                let value = self
                    .get(
                        s,
                        "changes/startPageToken",
                        &[("supportsAllDrives", "true".into())],
                    )
                    .await?;
                cursor = value["startPageToken"]
                    .as_str()
                    .context("Drive changes cursor missing")?
                    .into();
                self.catalog
                    .library
                    .set_value("drive_changes_cursor", &cursor)?;
            }
        }
        let roots = self.catalog.roots()?;
        for root in roots.iter().filter(|r| r.enabled) {
            // A scan with a failed final sweep stays eligible even if its local index is complete.
            if root.initialized && self.scan_generation(&root.id)?.is_none() {
                continue;
            }
            match self.scan_root(s, root).await {
                Ok(count) => {
                    if !self.catalog.roots()?.iter().any(|r|r.id==root.id && r.initialized){continue;}
                    self.catalog.notify(
                        "Library connected",
                        &format!("{} · {count} sounds added", root.name),
                        &root.id,
                        "",
                    )?;
                }
                Err(e) => {
                    self.catalog.mark_error(&root.id, &format!("{e:#}"))?;
                }
            }
        }
        self.work_publications(s).await?;
        if production {
            crate::production::sync(s).await?;
            crate::production::work_folder(s).await?;
            self.work_publications(s).await?;
            return Ok(());
        }
        let mut page = cursor;
        let mut changes_count = 0u64;
        loop {
            let response=match self.get(s,"changes",&[("pageToken",page.clone()),("pageSize","1000".into()),("fields",format!("nextPageToken,newStartPageToken,changes(fileId,removed,file({FIELDS}))")),("includeItemsFromAllDrives","true".into()),("supportsAllDrives","true".into())]).await {
                Ok(value)=>value,
                Err(e) if e.downcast_ref::<reqwest::Error>().is_some_and(|r|r.status()==Some(StatusCode::GONE))=>{
                    self.catalog.library.set_value("drive_changes_cursor","")?;
                    for root in self.catalog.roots()?.iter().filter(|r|r.enabled){self.catalog.update_root(&root.id,"rescan")?;self.restart_scan(&root.id)?;}
                    return Ok(());
                }
                Err(e)=>return Err(e),
            };
            let changes = response["changes"]
                .as_array()
                .context("Drive changes response missing")?;
            changes_count += self.apply_drive_changes(s, changes).await?;
            if let Some(next) = response["nextPageToken"].as_str() {
                self.catalog.library.set_value("drive_changes_cursor",next)?;
                page = next.into();
            } else {
                let next = response["newStartPageToken"].as_str().unwrap_or(&page);
                self.catalog
                    .library
                    .set_value("drive_changes_cursor", next)?;
                break;
            }
        }
        // Coalesce every folder change in this feed into one resumable crawl per root.
        for root in self.catalog.roots()?.iter().filter(|r|r.enabled && !r.initialized){self.scan_root(s,root).await?;}
        self.work_publications(s).await?;
        if changes_count > 0 {
            self.catalog.notify(
                "New sounds",
                &format!("{changes_count} sounds are ready to explore"),
                "",
                "",
            )?;
        }
        Ok(())
    }
    pub(crate) async fn apply_drive_changes(&self,s:&AppState,changes:&[Value])->Result<u64> {
        let roots = self.catalog.roots()?;
        let mut rescans=std::collections::HashSet::new();
        let mut changes_count=0;
        let candidates = changes.iter().filter(|change| change["removed"] != true && change["file"]["trashed"] != true)
            .flat_map(|change| [change["fileId"].as_str(), change["file"]["shortcutDetails"]["targetId"].as_str()])
            .flatten().filter(|id| !id.is_empty()).map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>();
        let mut managed = self.managed_files(s, &candidates.iter().cloned().collect::<Vec<_>>()).await?;
        let mut checked = candidates;
        let mut touched = std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
        for change in changes {
            let id = change["fileId"].as_str().unwrap_or("");
            for root in roots.iter().filter(|r| r.enabled) {
                let known: bool = self.catalog.library.connect()?.query_row(
                    "SELECT EXISTS(SELECT 1 FROM drive_nodes WHERE root_id=?1 AND file_id=?2)",
                    rusqlite::params![root.id, id],
                    |r| r.get(0),
                )?;
                if change["removed"] == true || change["file"]["trashed"] == true {
                    let shortcut:bool=self.catalog.library.connect()?.query_row("SELECT EXISTS(SELECT 1 FROM drive_shortcuts WHERE root_id=?1 AND shortcut_id=?2)",rusqlite::params![root.id,id],|r|r.get(0))?;
                    if shortcut {
                        self.catalog.library.connect()?.execute("DELETE FROM drive_shortcuts WHERE root_id=?1 AND shortcut_id=?2",rusqlite::params![root.id,id])?;
                        self.catalog.update_root(&root.id,"rescan")?;self.restart_scan(&root.id)?;self.wake.notify_one();
                    }
                    if known {
                        touched.entry(root.id.clone()).or_default().extend(self.catalog.remove_subtree(&root.id, id)?);
                    }
                    continue;
                }
                let mut file=match self.resolve_shortcut(s,root,change["file"].clone()).await {
                    Ok(file)=>file,
                    Err(error)=>{self.catalog.update_root(&root.id,"rescan")?;self.catalog.mark_error(&root.id,&format!("Shortcut retry: {error:#}"))?;continue;}
                };
                if let Some(parents)=self.shortcut_parents(&root.id,&file.id)?{file.parents=parents;}
                // A shortcut can resolve through more than one intermediate file.
                if checked.insert(file.id.clone()) {
                    managed.extend(self.managed_files(s, std::slice::from_ref(&file.id)).await?);
                }
                if managed.contains(&file.id) {
                    continue;
                }
                let inside = file
                    .parents
                    .iter()
                    .any(|parent| self.catalog.context(root, parent).ok().flatten().is_some());
                if !inside {
                    if known {
                        touched.entry(root.id.clone()).or_default().extend(self.catalog.remove_subtree(&root.id, id)?);
                    }
                    // Drive's change feed covers the whole account. Do not rescan this root
                    // for unrelated files outside it; new in-root folders trigger a scan below.
                    continue;
                }
                if file.folder() {
                    if crate::production::enabled(s) {
                        let generation=self.scan_generation(&root.id)?.unwrap_or_else(||"incremental".into());
                        self.catalog.upsert(root,&file,&generation)?;
                        crate::production::enqueue_folder(s,root,&file).await?;
                    } else if rescans.insert(root.id.clone()) {
                        self.catalog.update_root(&root.id,"rescan")?;
                        self.restart_scan(&root.id)?;
                        self.wake.notify_one();
                    }
                    continue;
                }
                let generation=self.scan_generation(&root.id)?.unwrap_or_else(||"incremental".into());
                let fresh = match self.catalog.upsert(root, &file, &generation) {
                    Ok(v) => v,
                    Err(e) => {
                        // File's parent folder may not be in drive_nodes yet (e.g. folder
                        // and file arrived in the same change batch, folder last). Trigger
                        // a full rescan so the next tick picks up all pending files.
                        tracing::warn!(root=%root.id, file=%file.id, error=%e, "upsert skipped; scheduling rescan");
                        if let Err(re) = self.catalog.update_root(&root.id, "rescan") {
                            tracing::warn!(error=%re, "failed to schedule rescan after upsert skip");
                        }
                        continue;
                    }
                };
                if known || file.id != id {
                    touched.entry(root.id.clone()).or_default().insert(file.id.clone());
                }
                if audio::validate_audio_extension(std::path::Path::new(&file.name)).is_ok() {
                    self.enqueue_publication(root,&file)?;
                    if fresh {
                        changes_count += 1;
                    }
                } else if file.name.to_ascii_lowercase().ends_with(".fst") {
                    crate::presets::discover(s, root, &file, fresh).await?;
                } else if crate::catalog_extras::direct(&file.name) {
                    crate::catalog_extras::discover(s,root,&file).await?;
                } else if crate::covers::image_file(&file.name) {
                    crate::covers::discover(s, root, &file).await?;
                } else if file.zip() {
                    self.route_zip(s, root, &file).await?;
                }
            }
        }
        // Keep the page replayable until remote removal has succeeded. Only affected nodes
        // (including descendants of removed folders) need reconciliation.
        for (root, files) in touched {
            let files = files.into_iter().collect::<Vec<_>>();
            self.hide_removed_files(s, &root, &files).await?;
            crate::presets::reconcile_root(s, &root, Some(&files)).await?;
            crate::catalog_extras::reconcile(s,&root,&files).await?;
        }
        Ok(changes_count)
    }
    pub(crate) async fn raw_file(&self, s: &AppState, file: &DriveFile) -> Result<PathBuf> {
        let size = file.size.parse::<u64>()?;
        ensure!(
            size > 0 && size <= 512 * 1024 * 1024,
            "Drive asset exceeds the 512 MB download limit"
        );
        let dir = self.staging_dir()?;
        let key = hex::encode(Sha256::digest(
            format!("{}:{}", file.id, content_version(file)).as_bytes(),
        ));
        let path = dir.join(format!("{key}.part"));
        ensure!(!path.is_symlink(), "Unsafe original staging path");
        let _lease = self.lease(&path);
        self.reserve_raw(&path, size)?;
        let mut offset = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if offset > size {
            tokio::fs::remove_file(&path).await?;
            offset = 0;
        }
        if offset < size {
            let mut request = s
                .http
                .get(format!("{}/files/{}", self.api(), file.id))
                .query(&[("alt", "media"), ("supportsAllDrives", "true")])
                .bearer_auth(self.token(s).await?);
            if offset > 0 {
                request = request.header(header::RANGE, format!("bytes={offset}-"));
            }
            let mut response = request.send().await?.error_for_status()?;
            if offset > 0 && response.status() != StatusCode::PARTIAL_CONTENT {
                offset = 0;
            }
            if response.status() == StatusCode::PARTIAL_CONTENT {
                let range = response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                ensure!(
                    range.starts_with(&format!("bytes {offset}-")),
                    "Drive returned an unexpected download range"
                );
            }
            self.catalog.library.ensure_space(&dir, size - offset)?;
            let mut out = tokio::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(offset > 0)
                .truncate(offset == 0)
                .open(&path)
                .await?;
            while let Some(chunk) = response.chunk().await? {
                offset += chunk.len() as u64;
                ensure!(offset <= size, "Drive asset exceeded its declared size");
                out.write_all(&chunk).await?;
            }
            out.sync_all().await?;
        }
        ensure!(
            offset == size,
            "Drive download interrupted; retry to resume"
        );
        let copy = path.clone();
        let digest = tokio::task::spawn_blocking(move || hash_file(&copy)).await??;
        if r9_cloud_library::cloud::valid_sha(&file.sha256_checksum)
            && digest != file.sha256_checksum
        {
            let _ = tokio::fs::remove_file(&path).await;
            anyhow::bail!(
                "Drive content changed during download; refresh the source before retrying"
            );
        }
        Ok(path)
    }
    pub async fn asset(&self, s: &AppState, id: &str) -> Result<PathBuf> {
        self.asset_on_demand(s, id).await
    }
    fn sign(&self, id: &str, kind: &str, expires: i64) -> String {
        let mut h = Hmac::<Sha256>::new_from_slice(self.signing_key.as_bytes()).unwrap();
        h.update(format!("{id}|{kind}|{expires}").as_bytes());
        hex::encode(h.finalize().into_bytes())
    }
    pub fn url(&self, s: &AppState, id: &str, kind: &str) -> String {
        let expires = chrono::Utc::now().timestamp() + 180;
        format!(
            "{}/v1/media/{id}/{kind}?expires={expires}&signature={}",
            s.config.public_api_url,
            self.sign(id, kind, expires)
        )
    }
}
pub(crate) async fn event_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    sample: &str,
    action: &str,
) -> Result<()> {
    let seq: i64 = sqlx::query("UPDATE catalog_clock SET value=value+1 WHERE id=1 RETURNING value")
        .fetch_one(&mut **tx)
        .await?
        .try_get("value")?;
    let id = format!("{seq:020}");
    sqlx::query("INSERT INTO catalog_events VALUES($1,$2,$3)")
        .bind(id)
        .bind(sample)
        .bind(action)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
/// For background work that goes through the whole catalog: whether there can be
/// anything new in it since the last time nothing was left to do. Adding, moving
/// and publishing sounds all move the catalog's clock; what does not (a renamed
/// Drive folder, say) is found by looking again now and then.
#[derive(Default)]
pub(crate) struct CatalogWatch(Option<(i64, Instant)>);
impl CatalogWatch {
    const LOOK_AGAIN: Duration = Duration::from_secs(600);

    fn due(&self, clock: i64, now: Instant) -> bool {
        self.0.is_none_or(|(done, at)| done != clock || now.duration_since(at) >= Self::LOOK_AGAIN)
    }
    /// The catalog's clock when there is a reason to look; give it to `done`
    /// after a look that left nothing to do.
    pub async fn changed(&self, s: &AppState) -> Result<Option<i64>> {
        let clock: i64 = sqlx::query_scalar("SELECT value FROM catalog_clock WHERE id=1").fetch_one(&s.db).await?;
        Ok(self.due(clock, Instant::now()).then_some(clock))
    }
    pub fn done(&mut self, clock: i64) {
        self.0 = Some((clock, Instant::now()));
    }
}
#[cfg(test)]
#[test]
fn a_catalog_is_looked_at_when_it_changed_and_now_and_then() {
    let mut watch = CatalogWatch::default();
    assert!(watch.due(5, Instant::now()), "never looked at");
    watch.done(5);
    assert!(!watch.due(5, Instant::now()), "nothing moved");
    assert!(watch.due(6, Instant::now()), "something was added");
    assert!(watch.due(5, Instant::now() + CatalogWatch::LOOK_AGAIN), "a while ago");
}
pub fn start(s: AppState) {
    crate::drive_scan::start(s.clone());
    crate::dedupe::start(s.clone());
    if std::env::var("MEDIA_WORKER_MODE").as_deref()!=Ok("external") {crate::catalog_audio::start(s.clone());crate::taxonomy_admin::start(s.clone());}
    let worker = s.clone();
    tokio::spawn(async move {
        let _ = sqlx::query(
            "UPDATE source_jobs SET state='retry' WHERE kind='zip' AND state='running'",
        )
        .execute(&worker.db)
        .await;
        let mut last_repair: Option<Instant> = None;
        loop {
            let _ = worker.sources.maintain_media();
            let _ = worker.sources.flush_audit(&worker).await;
            if last_repair.is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
                let _ = worker.sources.reconcile_removed(&worker).await;
                last_repair = Some(Instant::now());
            }
            match worker.sources.work_one(&worker).await {
                Ok(true) => {}
                _ => tokio::time::sleep(Duration::from_secs(3)).await,
            }
        }
    });
    tokio::spawn(async move {
        loop {
            if let Err(e) = s.sources.tick(&s).await {
                tracing::warn!(error=%e,"Drive source refresh deferred");
            }
            let pending=s.sources.catalog.roots().unwrap_or_default().iter().any(|r|r.enabled && !r.initialized);
            tokio::select! {_=tokio::time::sleep(Duration::from_secs(if crate::production::enabled(&s){2}else if pending{5}else{15}))=>{},_=s.sources.wake.notified()=>{}}
        }
    });
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceInput {
    pub folder_url: String,
    pub name: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub auto_zip: bool,
    pub rights_accepted: bool,
    #[serde(default)]
    pub zip_mode: Option<String>,
}
pub async fn list(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let mut roots = vec![];
    for root in s.sources.catalog.roots()? {
        let mut value = serde_json::to_value(&root).map_err(anyhow::Error::from)?;
        value["zipMode"] = json!(crate::drive_extract::zip_mode(&s, &root).await?);
        value["importProgress"] = s.sources.import_progress(&root.id)?;
        roots.push(value);
    }
    Ok(Json(
        json!({"configured":Sources::configured(&s),"storage":s.sources.storage_usage()?,"roots":roots,"resources":s.sources.catalog.resources()?,"notifications":s.sources.catalog.notifications(false)?,"jobs":sqlx::query("SELECT id,kind,state,attempts,error FROM source_jobs WHERE state IN ('queued','running','retry','failed') ORDER BY next_attempt,id LIMIT 100").fetch_all(&s.db).await?.iter().map(|r|json!({"id":r.get::<String,_>("id"),"kind":r.get::<String,_>("kind"),"state":r.get::<String,_>("state"),"attempts":r.get::<i64,_>("attempts"),"error":r.get::<String,_>("error")})).collect::<Vec<_>>(),"pollSeconds":15}),
    ))
}
pub async fn add(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Json(input): Json<SourceInput>,
) -> ApiResult<Json<Value>> {
    if !input.rights_accepted {
        return Err(ApiError::bad(
            "Confirm rights to distribute these sounds to workspace customers",
        ));
    }
    if !Sources::configured(&s) {
        return Err(ApiError::config("Google Drive server connection"));
    }
    if input.zip_mode.as_deref()==Some("extract-drive") {return Err(ApiError::bad("Use index (Remote ZIP); Drive extraction is retired"));}
    let zip_mode = crate::drive_extract::validate_mode(
        input
            .zip_mode
            .as_deref()
            .unwrap_or(if input.auto_zip { "index" } else { "off" }),
    )
    .map_err(|e| ApiError::bad(e.to_string()))?;
    let id = parse_folder(&input.folder_url).map_err(|e| ApiError::bad(e.to_string()))?;
    let data = s
        .sources
        .get(
            &s,
            &format!("files/{id}"),
            &[
                ("fields", FIELDS.into()),
                ("supportsAllDrives", "true".into()),
            ],
        )
        .await
        .map_err(|_| {
            ApiError::bad("Folder could not be read by the server's connected Google account")
        })?;
    let file: DriveFile =
        serde_json::from_value(data).map_err(|_| ApiError::bad("Invalid folder response"))?;
    if !file.folder() || file.trashed {
        return Err(ApiError::bad("Choose an accessible Google Drive folder"));
    }
    for existing in s.sources.catalog.roots()? {
        if existing.id == id {
            continue;
        }
        for (start, target) in [(&id, &existing.id), (&existing.id, &id)] {
            let mut current = start.clone();
            let mut seen = std::collections::HashSet::new();
            for _ in 0..128 {
                if current == *target {
                    return Err(ApiError::bad(
                        "Sources cannot overlap. Choose independent root folders.",
                    ));
                }
                if !seen.insert(current.clone()) {
                    break;
                }
                let parent = s
                    .sources
                    .get(
                        &s,
                        &format!("files/{current}"),
                        &[
                            ("fields", "parents".into()),
                            ("supportsAllDrives", "true".into()),
                        ],
                    )
                    .await
                    .map_err(|_| ApiError::bad("Could not verify folder ancestry"))?;
                let Some(next) = parent["parents"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_str)
                else {
                    break;
                };
                current = next.to_owned();
            }
        }
    }
    s.sources.catalog.add_root_audited(
        &id,
        if input.name.trim().is_empty() {
            &file.name
        } else {
            &input.name
        },
        input.primary,
        zip_mode != "off",
        &owner.sub,
    )?;
    crate::drive_extract::set_zip_mode(&s, &id, zip_mode).await?;
    s.sources.flush_audit(&s).await?;
    s.sources.wake.notify_one();
    Ok(Json(json!({"ok":true,"id":id})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "camelCase")]
pub struct SourceAction {
    pub action: String,
    #[serde(default)]
    pub zip_mode: Option<String>,
}
pub async fn update(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Path(id): Path<String>,
    Json(input): Json<SourceAction>,
) -> ApiResult<Json<Value>> {
    if input.action == "zip-mode" {
        if input.zip_mode.as_deref()==Some("extract-drive") {return Err(ApiError::bad("Drive extraction is retired. Use Remote ZIP"));}
        let mode = crate::drive_extract::validate_mode(input.zip_mode.as_deref().unwrap_or(""))
            .map_err(|e| ApiError::bad(e.to_string()))?;
        if !s.sources.catalog.roots()?.iter().any(|r| r.id == id) {
            return Err(ApiError::not_found());
        }
        crate::drive_extract::set_zip_mode(&s, &id, mode).await?;
        s.sources
            .catalog
            .update_root_audited(&id, "rescan", &owner.sub)?;
        s.sources.flush_audit(&s).await?;
        let mut tx = s.db.begin().await?;
        crate::metadata::audit_tx(
            &mut tx,
            &owner.sub,
            "source.zip-mode",
            &id,
            json!({}),
            json!({"zipMode":mode}),
            "Owner changed archive handling",
        )
        .await?;
        tx.commit().await?;
        s.sources.wake.notify_one();
        return Ok(Json(json!({"ok":true})));
    }
    s.sources
        .catalog
        .update_root_audited(&id, &input.action, &owner.sub)
        .map_err(|e| ApiError::bad(e.to_string()))?;
    if input.action == "autoZipOn" || input.action == "autoZipOff" {
        crate::drive_extract::set_zip_mode(
            &s,
            &id,
            if input.action == "autoZipOn" {
                "index"
            } else {
                "off"
            },
        )
        .await?;
    }
    if input.action == "pause" || input.action == "remove" {
        sqlx::query("UPDATE drive_archive_jobs SET state='paused',error=$1,updated_at=$2 WHERE root_id=$3 AND state IN ('queued','running','retry')").bind(if input.action=="pause"{"Source paused"}else{"Source removed"}).bind(routes::now()).bind(&id).execute(&s.db).await?;
    }
    if input.action == "resume" {
        sqlx::query("UPDATE drive_archive_jobs SET state='queued',error='',next_attempt=0,updated_at=$1 WHERE root_id=$2 AND state='paused' AND error='Source paused'").bind(routes::now()).bind(&id).execute(&s.db).await?;
    }
    if input.action == "rescan" {
        s.sources.restart_scan(&id)?;
        // An explicit retry should also recover archive indexing after a fixed failure.
        let jobs = sqlx::query(
            "SELECT id,payload FROM source_jobs WHERE kind='zip' AND state IN ('retry','failed')",
        )
        .fetch_all(&s.db)
        .await?;
        for job in jobs {
            let payload: Value = serde_json::from_str(&job.try_get::<String, _>("payload")?)
                .map_err(anyhow::Error::from)?;
            if payload["rootId"].as_str() == Some(id.as_str()) {
                sqlx::query("UPDATE source_jobs SET state='queued',next_attempt=0,error='' WHERE id=$1 AND state IN ('retry','failed')").bind(job.try_get::<String,_>("id")?).execute(&s.db).await?;
            }
        }
    }
    if matches!(input.action.as_str(), "pause" | "remove") {
        crate::presets::reconcile_root(&s, &id, None).await?;
        crate::catalog_extras::reconcile_root(&s,&id).await?;
    }
    if input.action == "remove" {
        s.sources.hide_removed(&s, &id).await?;
    }
    s.sources.flush_audit(&s).await?;
    s.sources.wake.notify_one();
    Ok(Json(json!({"ok":true})))
}
/// Catalog events per page of `/v1/catalog/changes`.
const CATALOG_PAGE: usize = 500;
#[derive(Deserialize, Default)]
pub struct DeltaQuery {
    #[serde(default)]
    pub cursor: String,
    /// `total=1`: also count every published sound, so a client can tell
    /// whether its own library is complete.
    #[serde(default)]
    pub total: u8,
}
pub async fn changes(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<DeltaQuery>,
) -> ApiResult<Response> {
    if q.cursor.len() > 100 {
        return Err(ApiError::bad("Invalid catalog cursor"));
    }
    // One database round trip per page, including removals. A per-event SELECT
    // multiplied hosted database latency by up to 200 on every catalog sync.
    // Only the newest event of each sound is sent: an event carries the sound's
    // current state, so older ones are superseded. Re-analysis and metadata
    // passes wrote ~6 events per sound, and a new install paged through all of
    // them before its packs were complete. A newer event is always after the
    // cursor, so the check only looks there (1 ms once a client is current).
    let columns = routes::CATALOG_SAMPLE_COLUMNS;
    let waveform_columns = routes::CATALOG_WAVEFORM_COLUMNS;
    let waveform_join = routes::CATALOG_WAVEFORM_JOIN;
    let rows = sqlx::query(&format!(
        "SELECT e.id AS event_id,e.sample_id,{columns},{waveform_columns},m.payload,p.title AS pack_name,l.state AS lifecycle_state FROM (SELECT c.id,c.sample_id FROM catalog_events c WHERE c.id>$1 AND NOT EXISTS (SELECT 1 FROM catalog_events n WHERE n.id>$1 AND n.sample_id=c.sample_id AND n.id>c.id) ORDER BY c.id LIMIT {CATALOG_PAGE}) e LEFT JOIN samples s ON s.id=e.sample_id AND s.status='published' LEFT JOIN packs p ON p.id=s.pack_id AND p.status='published' LEFT JOIN asset_metadata_effective m ON m.asset_id=s.id LEFT JOIN pack_lifecycle l ON l.pack_id=s.pack_id {waveform_join} ORDER BY e.id",
    ))
    .bind(&q.cursor)
    .fetch_all(&s.db)
    .await?;
    let mut events = vec![];
    let mut cursor = q.cursor;
    for row in rows {
        cursor = row.try_get("event_id")?;
        let id: String = row.try_get("sample_id")?;
        events.push(
            if let Some(pack) = row.try_get::<Option<String>, _>("pack_name")? {
                let mut v = routes::sample_json(&row)?;
                v["packName"] = json!(pack);
                json!({"action":"upsert","sample":v})
            } else {
                json!({"action":"remove","id":id,"hiddenByOwner":row.try_get::<Option<String>,_>("lifecycle_state")?.is_some_and(|v|v!="published")})
            },
        );
    }
    let mut page = json!({"cursor":cursor,"hasMore":events.len()==CATALOG_PAGE,"events":events});
    if q.total == 1 {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.status='published' AND p.status='published'")
            .fetch_one(&s.db).await?;
        page["total"] = json!(total);
    }
    routes::catalog_response(page, &headers)
}
/// Sounds per page of `/v1/catalog/snapshot`.
const SNAPSHOT_PAGE: usize = 1000;
#[derive(Deserialize, Default)]
pub struct SnapshotQuery {
    /// The last sound ID of the page before; empty for the first page.
    #[serde(default)]
    pub after: String,
    /// `waveforms`: only the overview waveform of each sound.
    #[serde(default)]
    pub fields: String,
    #[serde(default)]
    pub total: u8,
}
/// Every published sound, for a library that starts from nothing. Paging the
/// sounds themselves is a primary-key range; reading the same from the change
/// feed has to skip every superseded event first. Waveforms are four fifths of
/// the bytes, so they are a second pass and names, packs and covers come first.
///
/// `cursor` is where the change feed stood before the page was read. A client
/// follows the feed from the first page's cursor once it has every page, so a
/// change made meanwhile is not lost.
pub async fn snapshot(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SnapshotQuery>,
) -> ApiResult<Response> {
    if q.after.len() > 100 {
        return Err(ApiError::bad("Invalid catalog position"));
    }
    if q.fields == "waveforms" {
        let rows = sqlx::query(&format!(
            "SELECT s.id,w.coverage,w.duration,w.rate,d.overview,d.frames,d.lanes,d.content_key FROM samples s JOIN packs p ON p.id=s.pack_id AND p.status='published' JOIN sample_waveforms sw ON sw.sample_id=s.id JOIN waveform_peak_cache w ON w.content_key=sw.content_key JOIN waveform_details d ON d.content_key=sw.content_key WHERE s.status='published' AND s.id>$1 ORDER BY s.id LIMIT {SNAPSHOT_PAGE}"
        )).bind(&q.after).fetch_all(&s.db).await?;
        let mut after = q.after;
        let mut waveforms = Vec::with_capacity(rows.len());
        for row in &rows {
            after = row.try_get("id")?;
            waveforms.push(json!({"id":after,"waveformDuration":row.try_get::<f64,_>("coverage")?,"duration":row.try_get::<f64,_>("duration")?,
                "waveformV3":{"peaks":row.try_get::<String,_>("overview")?,"frames":row.try_get::<i64,_>("frames")?,
                    "rate":row.try_get::<i64,_>("rate")?,"lanes":row.try_get::<i64,_>("lanes")?,"version":row.try_get::<String,_>("content_key")?}}));
        }
        return routes::catalog_response(json!({"after":after,"hasMore":rows.len()==SNAPSHOT_PAGE,"waveforms":waveforms}), &headers);
    }
    let cursor: String = sqlx::query_scalar("SELECT COALESCE(max(id),'') FROM catalog_events").fetch_one(&s.db).await?;
    let columns = routes::CATALOG_SAMPLE_COLUMNS.replace("s.waveform,", "CAST('[]' AS TEXT) AS waveform,");
    let rows = sqlx::query(&format!(
        "SELECT {columns},m.payload,p.title AS pack_name FROM samples s JOIN packs p ON p.id=s.pack_id AND p.status='published' LEFT JOIN asset_metadata_effective m ON m.asset_id=s.id WHERE s.status='published' AND s.id>$1 ORDER BY s.id LIMIT {SNAPSHOT_PAGE}"
    )).bind(&q.after).fetch_all(&s.db).await?;
    let mut after = q.after;
    let mut samples = Vec::with_capacity(rows.len());
    for row in &rows {
        after = row.try_get("id")?;
        let mut sample = routes::sample_json(row)?;
        sample["packName"] = json!(row.try_get::<String, _>("pack_name")?);
        if let Some(sample) = sample.as_object_mut() {
            // Not used by a library, or part of the second pass.
            for key in ["waveform", "waveformDuration", "waveformStatus", "previewStatus", "sha256", "creditCost", "status"] {
                sample.remove(key);
            }
        }
        samples.push(sample);
    }
    let mut page = json!({"cursor":cursor,"after":after,"hasMore":rows.len()==SNAPSHOT_PAGE,"samples":samples});
    if q.total == 1 {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.status='published' AND p.status='published'")
            .fetch_one(&s.db).await?;
        page["total"] = json!(total);
    }
    routes::catalog_response(page, &headers)
}
#[derive(Deserialize)]
pub struct MediaQuery {
    pub expires: i64,
    pub signature: String,
}
pub async fn media(
    State(s): State<AppState>,
    Path((id, kind)): Path<(String, String)>,
    Query(q): Query<MediaQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if s.config.vps_auth.is_some() {
        return Err(ApiError::not_found());
    }
    let now = chrono::Utc::now().timestamp();
    if !["original", "preview"].contains(&kind.as_str()) || q.expires < now || q.expires > now + 600
    {
        return Err(ApiError::forbidden());
    }
    let expected = hex::decode(s.sources.sign(&id, &kind, q.expires)).unwrap_or_default();
    let provided = hex::decode(q.signature).unwrap_or_default();
    use subtle::ConstantTimeEq;
    if expected.len() != provided.len() || expected.ct_eq(&provided).unwrap_u8() != 1 {
        return Err(ApiError::forbidden());
    }
    let visible:i64=sqlx::query_scalar("SELECT COUNT(*) FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.id=$1 AND s.status='published' AND p.status='published'").bind(&id).fetch_one(&s.db).await?;
    if visible == 0 {
        return Err(ApiError::not_found());
    }
    let path = if kind == "preview" {
        s.sources.preview_on_demand(&s, &id).await?
    } else {
        s.sources.asset(&s, &id).await?
    };
    let lease = s.sources.lease(&path);
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| ApiError::not_found())?;
    let size = file
        .metadata()
        .await
        .map_err(|_| ApiError::not_found())?
        .len();
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let start = range
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|v| v.strip_suffix('-'))
        .and_then(|v| v.parse::<u64>().ok())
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
        .header(header::CACHE_CONTROL, "private, max-age=60")
        .header(header::ACCEPT_RANGES, "bytes");
    if start > 0 {
        response = response.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{}/{size}", size - 1),
        );
    }
    Ok(response
        .body(Body::from_stream({
            use futures_util::StreamExt;
            tokio_util::io::ReaderStream::new(file.take(size - start)).map(move |chunk| {
                let _keep_alive = &lease;
                chunk
            })
        }))
        .map_err(|e| ApiError::bad(e.to_string()))?)
}
pub async fn notifications(State(s): State<AppState>, _user: User) -> ApiResult<Json<Value>> {
    Ok(Json(s.sources.catalog.notifications(false)?))
}

impl Sources {
    pub(crate) async fn route_zip(&self, s: &AppState, root: &WatchRoot, file: &DriveFile) -> Result<()> {
        if crate::management::excluded(s, &root.id, &file.id).await? {
            return Ok(());
        }
        let (pack, _, _) = crate::pack_registry::identity(&file.name);
        let blocked: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM pack_lifecycle WHERE pack_id=$1 AND state='deleted'",
        )
        .bind(pack)
        .fetch_one(&s.db)
        .await?;
        if blocked > 0 {
            return Ok(());
        }
        match crate::drive_extract::zip_mode(s, root).await?.as_str() {
            "extract-drive" => self.queue_zip(s, root, file).await?,
            "index" => self.queue_zip(s, root, file).await?,
            _ => {}
        }
        Ok(())
    }
    async fn queue_zip(&self, s: &AppState, root: &WatchRoot, file: &DriveFile) -> Result<()> {
        let id = format!("zip:{}:{}:{}", root.id, file.id, content_version(file));
        sqlx::query("INSERT INTO source_jobs(id,kind,payload) VALUES($1,'zip',$2) ON CONFLICT(id) DO NOTHING")
            .bind(id).bind(json!({"rootId":root.id,"file":file}).to_string()).execute(&s.db).await?;
        Ok(())
    }
    async fn run_job(&self, s: &AppState, kind: &str, payload: &Value) -> Result<()> {
        ensure!(
            kind == "zip",
            "Background original downloads were replaced by on-demand media"
        );
        let root = self
            .catalog
            .roots()?
            .into_iter()
            .find(|r| Some(r.id.as_str()) == payload["rootId"].as_str())
            .context("Source was removed")?;
        let mut file_value = payload["file"].clone();
        // Drive occasionally omits `size` from change-feed payloads. Fetch the
        // real value instead of retrying the same parse error forever.
        if file_value["size"].as_str().unwrap_or("").trim().is_empty() {
            if let Some(id) = file_value["id"].as_str() {
                let data = self
                    .get(
                        s,
                        &format!("files/{id}"),
                        &[("fields", "size".into())],
                    )
                    .await?;
                if let Some(size) = data["size"].as_str() {
                    file_value["size"] = json!(size);
                }
            }
        }
        let file: DriveFile = serde_json::from_value(file_value)?;
        let original_id=file.id.clone();
        let file=self.resolve_shortcut(s,&root,serde_json::to_value(file)?).await?;
        if file.folder(){self.catalog.update_root(&root.id,"rescan")?;self.wake.notify_one();return Ok(());}
        if file.id!=original_id {self.catalog.upsert(&root,&file,"incremental")?;self.catalog.update_root(&root.id,"rescan")?;self.wake.notify_one();}
        self.index_zip(s, &root, &file).await?;
        self.hide_removed_files(s, &root.id, std::slice::from_ref(&file.id)).await?;
        Ok(())
    }
    pub async fn work_one(&self, s: &AppState) -> Result<bool> {
        if crate::connections::rejected(&s.config)? {
            return Ok(false);
        }
        let row=sqlx::query("SELECT id,kind,payload,attempts FROM source_jobs WHERE kind='zip' AND state IN ('queued','retry') AND next_attempt<=$1 ORDER BY next_attempt,id LIMIT 1").bind(routes::now()).fetch_optional(&s.db).await?;
        let Some(row) = row else { return Ok(false) };
        let id: String = row.try_get("id")?;
        let kind: String = row.try_get("kind")?;
        let payload: String = row.try_get("payload")?;
        let attempts: i64 = row.try_get("attempts")?;
        let job_payload: Value = serde_json::from_str(&payload)?;
        if !self
            .catalog
            .roots()?
            .iter()
            .any(|root| Some(root.id.as_str()) == job_payload["rootId"].as_str())
        {
            sqlx::query(
                "UPDATE source_jobs SET state='cancelled',error='Source was removed' WHERE id=$1",
            )
            .bind(&id)
            .execute(&s.db)
            .await?;
            return Ok(true);
        }
        sqlx::query("UPDATE source_jobs SET state='running' WHERE id=$1")
            .bind(&id)
            .execute(&s.db)
            .await?;
        match self
            .run_job(s, &kind, &serde_json::from_str(&payload)?)
            .await
        {
            Ok(()) => {
                sqlx::query("UPDATE source_jobs SET state='complete',error='' WHERE id=$1")
                    .bind(id)
                    .execute(&s.db)
                    .await?;
            }
            Err(e) => {
                let error = format!("{e:#}");
                tracing::warn!(job=%id,error=%error,"Source job will retry");
                sqlx::query("UPDATE source_jobs SET state='retry',attempts=attempts+1,next_attempt=$1,error=$2 WHERE id=$3").bind(routes::now()+(30_i64*(1_i64<<attempts.min(7))).min(3600)*1000).bind(error.chars().take(500).collect::<String>()).bind(id).execute(&s.db).await?;
            }
        }
        Ok(true)
    }
}

impl Sources {
    async fn current_catalog_revision(&self, s: &AppState) -> CatalogRevision {
        // A single API process shares one read (including a failed read) across all clients.
        // Only calls from active SSE connections trigger polling.
        let mut cached = self.catalog_revision.lock().await;
        if let Some(snapshot) = cached.as_ref().filter(|snapshot| snapshot.expires_at > tokio::time::Instant::now()) {
            return snapshot.clone();
        }
        #[cfg(test)]
        self.catalog_revision_reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let revision = match tokio::time::timeout(
            Duration::from_secs(4),
            sqlx::query_scalar::<_, Option<String>>("SELECT MAX(id) FROM catalog_events")
                .fetch_one(&s.db),
        )
        .await
        {
            Ok(Ok(revision)) => Some(revision.unwrap_or_default()),
            _ => None,
        };
        let snapshot = CatalogRevision {
            expires_at: tokio::time::Instant::now() + CATALOG_REVISION_INTERVAL,
            revision,
        };
        *cached = Some(snapshot.clone());
        snapshot
    }
}

/// Published catalog revision only; originals still require approved authentication.
pub async fn events(
    State(s): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<axum::response::sse::Sse<
    impl futures_util::Stream<Item = Result<axum::response::sse::Event, std::convert::Infallible>>,
>> {
    let mut last = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(100)
        .collect::<String>();
    let mut next = s.sources.current_catalog_revision(&s).await;
    if next.revision.is_none() {
        return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, "CATALOG_UNAVAILABLE", "Catalog temporarily unavailable".into()));
    }
    let stream = async_stream::stream! {
        while let Some(revision) = next.revision {
            if !revision.is_empty() && revision != last {
                last = revision.clone();
                yield Ok(axum::response::sse::Event::default().event("catalog").id(revision.clone()).data(json!({"revision":revision}).to_string()));
            }
            tokio::time::sleep_until(next.expires_at).await;
            next = s.sources.current_catalog_revision(&s).await;
        }
    };
    Ok(axum::response::sse::Sse::new(stream).keep_alive(
        axum::response::sse::KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keepalive"),
    ))
}

impl Sources {
    pub async fn flush_audit(&self, s: &AppState) -> Result<()> {
        let pending: Vec<(String, String, String, String, String, i64)> = {
            let db = self.catalog.library.connect()?;
            let mut st=db.prepare("SELECT id,actor_id,action,target_id,reason,created_at FROM source_audit_outbox LIMIT 100")?;
            let rows = st
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        for (id, actor, action, target, reason, at) in pending {
            sqlx::query("INSERT INTO audit_log VALUES($1,$2,$3,$4,'null','null',$5,$6) ON CONFLICT(id) DO NOTHING").bind(&id).bind(actor).bind(action).bind(target).bind(reason).bind(at).execute(&s.db).await?;
            self.catalog
                .library
                .connect()?
                .execute("DELETE FROM source_audit_outbox WHERE id=?1", [id])?;
        }
        Ok(())
    }
    async fn reconcile_removed(&self, s: &AppState) -> Result<()> {
        let active: std::collections::HashSet<String> =
            self.catalog.roots()?.into_iter().map(|r| r.id).collect();
        let roots = sqlx::query("SELECT a.root_id FROM source_assets a JOIN samples s ON s.id=a.sample_id WHERE s.status='published' UNION SELECT a.root_id FROM preset_sources a JOIN presets p ON p.id=a.preset_id WHERE p.status='published'")
            .fetch_all(&s.db)
            .await?;
        for row in roots {
            let id: String = row.try_get("root_id")?;
            if !active.contains(&id) {
                self.hide_removed(s, &id).await?;
                crate::presets::reconcile_root(s, &id, None).await?;
                crate::catalog_extras::reconcile_root(s,&id).await?;
            }
        }
        Ok(())
    }
}
