//! Drive metadata stays in SQLite. Original audio is fetched only when requested.
use crate::{audio, library::color_for, Library, Sample};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchRoot {
    pub id: String,
    pub name: String,
    pub primary: bool,
    pub enabled: bool,
    pub auto_zip: bool,
    pub initialized: bool,
    pub last_scan: i64,
    pub error: Option<String>,
    pub files: i64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub parents: Vec<String>,
    pub version: String,
    pub size: String,
    pub sha256_checksum: String,
    pub md5_checksum: String,
    pub modified_time: String,
    pub trashed: bool,
}
impl DriveFile {
    pub fn folder(&self) -> bool {
        self.mime_type == "application/vnd.google-apps.folder"
    }
    pub fn zip(&self) -> bool {
        self.name.to_lowercase().ends_with(".zip")
    }
}
#[derive(Clone)]
pub struct Catalog {
    pub library: Library,
}
#[derive(Clone)]
pub struct FolderContext {
    pub path: String,
    pub pack: String,
    pub pack_id: String,
}
impl Catalog {
    pub fn new(library: Library) -> Result<Self> {
        library.connect()?.execute_batch("CREATE TABLE IF NOT EXISTS drive_watches(id TEXT PRIMARY KEY,name TEXT NOT NULL,is_primary INTEGER NOT NULL DEFAULT 0,enabled INTEGER NOT NULL DEFAULT 1,auto_zip INTEGER NOT NULL DEFAULT 0,initialized INTEGER NOT NULL DEFAULT 0,last_scan INTEGER NOT NULL DEFAULT 0,error TEXT,removed INTEGER NOT NULL DEFAULT 0);CREATE TABLE IF NOT EXISTS drive_nodes(root_id TEXT NOT NULL REFERENCES drive_watches(id),file_id TEXT NOT NULL,parent_id TEXT NOT NULL,payload TEXT NOT NULL,path TEXT NOT NULL,pack TEXT NOT NULL,pack_id TEXT NOT NULL,sample_id TEXT,generation TEXT NOT NULL,removed INTEGER NOT NULL DEFAULT 0,PRIMARY KEY(root_id,file_id));CREATE INDEX IF NOT EXISTS drive_nodes_parent ON drive_nodes(root_id,parent_id);CREATE INDEX IF NOT EXISTS drive_nodes_sample ON drive_nodes(sample_id);CREATE TABLE IF NOT EXISTS notifications(id TEXT PRIMARY KEY,title TEXT NOT NULL,body TEXT NOT NULL,root_id TEXT NOT NULL,pack TEXT NOT NULL,created_at INTEGER NOT NULL,read_at INTEGER);CREATE TABLE IF NOT EXISTS pack_catalog(id TEXT PRIMARY KEY,name TEXT NOT NULL,color TEXT NOT NULL,root_id TEXT NOT NULL,path TEXT NOT NULL);")?;
        library.connect()?.execute_batch("CREATE TABLE IF NOT EXISTS source_audit_outbox(id TEXT PRIMARY KEY,actor_id TEXT NOT NULL,action TEXT NOT NULL,target_id TEXT NOT NULL,reason TEXT NOT NULL,created_at INTEGER NOT NULL)")?;
        // Packs the user has been told about, so a pack published in many
        // batches is announced once (kept apart from the 500-line bell list).
        library.connect()?.execute_batch("CREATE TABLE IF NOT EXISTS announced_packs(pack_key TEXT PRIMARY KEY,announced_at INTEGER NOT NULL)")?;
        Ok(Self { library })
    }
    pub fn roots(&self) -> Result<Vec<WatchRoot>> {
        let db = self.library.connect()?;
        let mut stmt=db.prepare("SELECT w.id,w.name,w.is_primary,w.enabled,w.auto_zip,w.initialized,w.last_scan,w.error,(SELECT count(*) FROM drive_nodes n WHERE n.root_id=w.id AND n.removed=0 AND n.sample_id IS NOT NULL) FROM drive_watches w WHERE w.removed=0 ORDER BY w.is_primary DESC,w.name")?;
        let result = stmt
            .query_map([], |r| {
                Ok(WatchRoot {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    primary: r.get(2)?,
                    enabled: r.get(3)?,
                    auto_zip: r.get(4)?,
                    initialized: r.get(5)?,
                    last_scan: r.get(6)?,
                    error: r.get(7)?,
                    files: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(result)
    }
    pub fn add_root(&self, id: &str, name: &str, primary: bool, auto_zip: bool) -> Result<()> {
        self.add_root_inner(id, name, primary, auto_zip, None)
    }
    pub fn add_root_audited(
        &self,
        id: &str,
        name: &str,
        primary: bool,
        auto_zip: bool,
        actor: &str,
    ) -> Result<()> {
        self.add_root_inner(id, name, primary, auto_zip, Some(actor))
    }
    fn add_root_inner(
        &self,
        id: &str,
        name: &str,
        primary: bool,
        auto_zip: bool,
        actor: Option<&str>,
    ) -> Result<()> {
        validate_id(id)?;
        ensure!(
            !name.trim().is_empty() && name.chars().count() <= 160,
            "Use a folder label of 1–160 characters"
        );
        let mut db = self.library.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM drive_watches WHERE removed=0",
            [],
            |r| r.get(0),
        )?;
        let existing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM drive_watches WHERE id=?1 AND removed=0)",
            [id],
            |r| r.get(0),
        )?;
        ensure!(
            count < 32 || existing,
            "Up to 32 Drive library roots are supported"
        );
        let was_primary: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM drive_watches WHERE id=?1 AND is_primary=1 AND removed=0)",
            [id],
            |r| r.get(0),
        )?;
        let primary = primary || count == 0 || was_primary;
        if primary {
            tx.execute("UPDATE drive_watches SET is_primary=0", [])?;
        }
        tx.execute("INSERT INTO drive_watches(id,name,is_primary,auto_zip) VALUES(?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET name=excluded.name,is_primary=excluded.is_primary,auto_zip=excluded.auto_zip,removed=0,enabled=1,initialized=0,error=NULL",params![id,name,primary,auto_zip])?;
        if let Some(actor) = actor {
            source_audit(
                &tx,
                actor,
                "source.added",
                id,
                "Owner authorized automatic workspace publication",
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn update_root(&self, id: &str, action: &str) -> Result<()> {
        self.update_root_inner(id, action, None)
    }
    pub fn update_root_audited(&self, id: &str, action: &str, actor: &str) -> Result<()> {
        self.update_root_inner(id, action, Some(actor))
    }
    fn update_root_inner(&self, id: &str, action: &str, actor: Option<&str>) -> Result<()> {
        let mut db = self.library.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        ensure!(
            tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM drive_watches WHERE id=?1 AND removed=0)",
                [id],
                |r| r.get::<_, bool>(0)
            )?,
            "Watched root not found"
        );
        match action {
            "pause" => {
                tx.execute("UPDATE drive_watches SET enabled=0 WHERE id=?1", [id])?;
            }
            "resume" => {
                tx.execute(
                    "UPDATE drive_watches SET enabled=1,initialized=0 WHERE id=?1",
                    [id],
                )?;
            }
            "primary" => {
                tx.execute("UPDATE drive_watches SET is_primary=0", [])?;
                tx.execute("UPDATE drive_watches SET is_primary=1 WHERE id=?1", [id])?;
            }
            "autoZipOn" | "autoZipOff" => {
                tx.execute(
                    "UPDATE drive_watches SET auto_zip=?1 WHERE id=?2",
                    params![action == "autoZipOn", id],
                )?;
            }
            "rescan" => {
                tx.execute("UPDATE drive_watches SET initialized=0 WHERE id=?1", [id])?;
            }
            "remove" => {
                tx.execute(
                    "UPDATE drive_watches SET removed=1,enabled=0,is_primary=0 WHERE id=?1",
                    [id],
                )?;
                tx.execute("UPDATE drive_nodes SET removed=1 WHERE root_id=?1", [id])?;
            }
            _ => anyhow::bail!("Unknown folder action"),
        };
        tx.execute("UPDATE drive_watches SET is_primary=1 WHERE id=(SELECT id FROM drive_watches WHERE removed=0 ORDER BY name,id LIMIT 1) AND NOT EXISTS(SELECT 1 FROM drive_watches WHERE is_primary=1 AND removed=0)", [])?;
        if let Some(actor) = actor {
            source_audit(&tx, actor, "source.updated", id, action)?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn context(&self, root: &WatchRoot, folder: &str) -> Result<Option<FolderContext>> {
        if folder == root.id {
            return Ok(Some(FolderContext {
                path: root.name.clone(),
                pack: root.name.clone(),
                pack_id: format!("drive:{}:{}", root.id, root.id),
            }));
        }
        Ok(self.library.connect()?.query_row("SELECT path,pack,pack_id FROM drive_nodes WHERE root_id=?1 AND file_id=?2 AND removed=0 AND json_extract(payload,'$.mimeType')='application/vnd.google-apps.folder'",params![root.id,folder],|r|Ok(FolderContext{path:r.get(0)?,pack:r.get(1)?,pack_id:r.get(2)?})).optional()?)
    }
    pub fn upsert(&self, root: &WatchRoot, file: &DriveFile, generation: &str) -> Result<bool> {
        validate_id(&file.id)?;
        ensure!(!file.trashed, "Cannot index trashed files");
        let parent = file
            .parents
            .iter()
            .find_map(|id| self.context(root, id).ok().flatten().map(|c| (id, c)))
            .context("Drive file is outside the selected root")?;
        let old: Option<String> = self
            .library
            .connect()?
            .query_row(
                "SELECT payload FROM drive_nodes WHERE root_id=?1 AND file_id=?2",
                params![root.id, file.id],
                |r| r.get(0),
            )
            .optional()?;
        let changed = old
            .as_ref()
            .and_then(|s| serde_json::from_str::<DriveFile>(s).ok())
            .is_none_or(|f| content_version(&f) != content_version(file));
        let pack_id = if file.folder() && parent.0 == &root.id || file.zip() {
            format!("drive:{}:{}", root.id, file.id)
        } else {
            parent.1.pack_id.clone()
        };
        let pack = if file.folder() && parent.0 == &root.id {
            file.name.clone()
        } else if file.zip() {
            Path::new(&file.name)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            parent.1.pack.clone()
        };
        let path = format!("{}/{}", parent.1.path, file.name);
        let is_audio = audio::validate_audio_extension(Path::new(&file.name)).is_ok();
        let mut sample_id: Option<String> = None;
        let db = self.library.connect()?;
        if is_audio {
            let identity = hex::encode(Sha256::digest(
                format!("drive:{}:{}", file.id, content_version(file)).as_bytes(),
            ));
            let id = identity;
            let existing = self.library.record(&id).ok();
            let mut sample = existing
                .as_ref()
                .map(|v| v.sample.clone())
                .unwrap_or_else(|| Sample {
                    id: id.clone(),
                    pack_product: String::new(),
                    folder_path: String::new(),
                    name: Path::new(&file.name)
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .replace('_', " "),
                    filename: file.name.clone(),
                    pack: pack.clone(),
                    pack_id: pack_id.clone(),
                    pack_series_id: pack_id.clone(),
                    pack_series_name: pack.clone(),
                    pack_genre: String::new(),
                    cover_asset_id: None,
                    category_ids: vec![],
                    instrument: crate::library::infer_instrument(&path.to_lowercase()).into(),
                    genre: "Uncategorized".into(),
                    kind: "Loop".into(),
                    bpm: crate::library::bpm_from_name(
                        Path::new(&file.name)
                            .file_stem()
                            .unwrap_or_default()
                            .to_str()
                            .unwrap_or(""),
                    ),
                    key: crate::library::key_from_name(
                        Path::new(&file.name)
                            .file_stem()
                            .unwrap_or_default()
                            .to_str()
                            .unwrap_or(""),
                    ),
                    duration: 0.,
                    sample_rate: 0,
                    channels: 0,
                    bytes: file.size.parse().unwrap_or(0),
                    tags: vec![root.name.clone(), parent.1.path.clone()],
                    waveform: vec![],
                    waveform_envelope: None,
                    waveform_v3: None,
                    waveform_duration: None,
                    features: vec![],
                    favorite: false,
                    source: "cloud".into(),
                    local_available: false,
                    ready: false,
                    color: color_for(&id),
                    cloud_state: "online".into(),
                    analysis_state: "pending".into(),
                    created_at: chrono::Utc::now().timestamp_millis(),
                });
            if existing.is_none() || sample.source == "cloud" {
                let parent_path = parent
                    .1
                    .path
                    .strip_prefix(&format!("{}/", root.name))
                    .unwrap_or("");
                sample.folder_path = parent_path
                    .split_once('/')
                    .map(|(_, p)| p)
                    .unwrap_or("")
                    .into();
                sample.pack = pack.clone();
                sample.pack_id = pack_id.clone();
                sample.pack_series_id = pack_id.clone();
                sample.pack_series_name = pack.clone();
                sample.name = Path::new(&file.name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .replace('_', " ");
                sample.filename = file.name.clone();
                sample.instrument = crate::library::infer_instrument(&path.to_lowercase()).into();
                sample.tags = vec![root.name.clone(), parent.1.path.clone()];
                if sample.cloud_state == "removed" {
                    sample.cloud_state = "online".into();
                }
            }
            db.execute("INSERT INTO samples VALUES(?1,?2,?3,'','drive-watch',NULL,?4,0) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload",params![id,format!("remote:{id}"),serde_json::to_string(&sample)?,sample.bytes as i64])?;
            sample_id = Some(id);
        }
        db.execute("INSERT INTO drive_nodes VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,0) ON CONFLICT(root_id,file_id) DO UPDATE SET parent_id=excluded.parent_id,payload=excluded.payload,path=excluded.path,pack=excluded.pack,pack_id=excluded.pack_id,sample_id=excluded.sample_id,generation=excluded.generation,removed=0",params![root.id,file.id,parent.0,serde_json::to_string(file)?,path,pack,pack_id,sample_id,generation])?;
        db.execute("INSERT INTO pack_catalog VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET name=excluded.name,path=excluded.path",params![pack_id,pack,color_for(&file.id),root.id,parent.1.path])?;
        Ok(changed && (is_audio || file.zip()))
    }
    pub fn removed(&self, root: &str, file: &str) -> Result<()> {
        self.remove_subtree(root, file).map(|_| ())
    }

    /// Include previously marked nodes so replaying a Drive page can retry publication.
    pub fn remove_subtree(&self, root: &str, file: &str) -> Result<Vec<String>> {
        let mut db = self.library.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let ids = {
            let mut statement = tx.prepare("WITH RECURSIVE subtree(id) AS(SELECT file_id FROM drive_nodes WHERE root_id=?1 AND file_id=?2 UNION SELECT n.file_id FROM drive_nodes n JOIN subtree p ON n.parent_id=p.id WHERE n.root_id=?1) UPDATE drive_nodes SET removed=1 WHERE root_id=?1 AND file_id IN(SELECT id FROM subtree) RETURNING file_id")?;
            let rows = statement.query_map(params![root, file], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<Vec<String>>>()?
        };
        tx.execute("UPDATE samples SET payload=json_set(payload,'$.cloudState','removed') WHERE source_path='' AND id IN(SELECT sample_id FROM drive_nodes WHERE root_id=?1 AND removed=1 AND sample_id IS NOT NULL) AND id NOT IN(SELECT sample_id FROM drive_nodes WHERE removed=0 AND sample_id IS NOT NULL)",[root])?;
        tx.commit()?;
        Ok(ids)
    }
    pub fn finish_scan(&self, root: &str, generation: &str) -> Result<()> {
        let missing: Vec<String> = {
            let db = self.library.connect()?;
            let mut st = db.prepare(
                "SELECT file_id FROM drive_nodes WHERE root_id=?1 AND generation!=?2 AND removed=0",
            )?;
            let v = st
                .query_map(params![root, generation], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            v
        };
        for id in missing {
            self.removed(root, &id)?;
        }
        self.library.connect()?.execute(
            "UPDATE drive_watches SET initialized=1,last_scan=?1,error=NULL WHERE id=?2",
            params![chrono::Utc::now().timestamp_millis(), root],
        )?;
        Ok(())
    }
    pub fn mark_error(&self, root: &str, error: &str) -> Result<()> {
        self.library.connect()?.execute(
            "UPDATE drive_watches SET error=?1 WHERE id=?2",
            params![error, root],
        )?;
        Ok(())
    }
    pub fn resource(&self, id: &str) -> Result<(WatchRoot, DriveFile, String)> {
        let db = self.library.connect()?;
        let row:(String,String,String)=db.query_row("SELECT n.root_id,n.payload,n.pack FROM drive_nodes n JOIN drive_watches w ON w.id=n.root_id WHERE n.file_id=?1 AND n.removed=0 AND w.removed=0 LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).context("File is not in an active watched folder")?;
        let root = self
            .roots()?
            .into_iter()
            .find(|r| r.id == row.0)
            .context("Watched folder is missing")?;
        Ok((root, serde_json::from_str(&row.1)?, row.2))
    }
    pub fn sample_source_id(&self, root: &WatchRoot, file: &str) -> Result<Option<String>> {
        Ok(self.library.connect()?.query_row("SELECT sample_id FROM drive_nodes WHERE root_id=?1 AND file_id=?2 AND removed=0",params![root.id,file],|r|r.get::<_,Option<String>>(0)).optional()?.flatten())
    }
    pub fn sample_source(&self, id: &str) -> Result<Option<(WatchRoot, DriveFile)>> {
        let file: Option<String> = self
            .library
            .connect()?
            .query_row(
                "SELECT file_id FROM drive_nodes WHERE sample_id=?1 AND removed=0 LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        file.map(|f| self.resource(&f).map(|(r, f, _)| (r, f)))
            .transpose()
    }
    pub fn resources(&self) -> Result<Value> {
        let db = self.library.connect()?;
        let mut st=db.prepare("SELECT n.file_id,n.payload,n.pack,n.path,w.name FROM drive_nodes n JOIN drive_watches w ON n.root_id=w.id WHERE n.removed=0 AND w.removed=0 AND n.sample_id IS NULL AND json_extract(n.payload,'$.mimeType')!='application/vnd.google-apps.folder' ORDER BY n.path LIMIT 500")?;
        let files=st.query_map([],|r|{let payload:String=r.get(1)?;Ok(json!({"id":r.get::<_,String>(0)?,"file":serde_json::from_str::<Value>(&payload).unwrap_or_default(),"pack":r.get::<_,String>(2)?,"path":r.get::<_,String>(3)?,"rootName":r.get::<_,String>(4)?}))})?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!(files))
    }
    pub fn notify(&self, title: &str, body: &str, root: &str, pack: &str) -> Result<Value> {
        let id = uuid::Uuid::new_v4().to_string();
        let created = chrono::Utc::now().timestamp_millis();
        self.library.connect()?.execute(
            "INSERT INTO notifications VALUES(?1,?2,?3,?4,?5,?6,NULL)",
            params![id, title, body, root, pack, created],
        )?;
        self.library.connect()?.execute("DELETE FROM notifications WHERE id IN(SELECT id FROM notifications ORDER BY created_at DESC LIMIT -1 OFFSET 500)",[])?;
        Ok(
            json!({"id":id,"title":title,"body":body,"rootId":root,"pack":pack,"createdAt":created,"read":false}),
        )
    }
    /// One bell line per pack. A pack whose sounds all just arrived is
    /// announced once ("New pack arrived"); later batches of the same pack,
    /// and sounds added to a pack the user already has, only update the count
    /// on that line, which stays read once read and keeps its place.
    /// Returns true only the first time a new pack is announced.
    pub fn notify_pack(&self, pack_id: &str, pack: &str, total: usize, new_pack: bool) -> Result<bool> {
        let key = if pack_id.is_empty() { pack } else { pack_id };
        let id = format!("pack:{key}");
        let body = format!("{total} sounds");
        let now = chrono::Utc::now().timestamp_millis();
        let db = self.library.connect()?;
        let first = db.execute("INSERT OR IGNORE INTO announced_packs(pack_key,announced_at) VALUES(?1,?2)", params![key, now])? > 0;
        if new_pack && first {
            db.execute(
                "INSERT INTO notifications VALUES(?1,'New pack arrived',?2,'',?3,?4,NULL) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
                params![id, body, pack, now],
            )?;
            db.execute("DELETE FROM notifications WHERE id IN(SELECT id FROM notifications ORDER BY created_at DESC LIMIT -1 OFFSET 500)", [])?;
            return Ok(true);
        }
        db.execute("UPDATE notifications SET body=?1 WHERE id=?2", params![body, id])?;
        Ok(false)
    }
    /// Every pack already in the library counts as announced: the first sync
    /// says "Library connected" once instead of a line per pack, and an app
    /// updated from a version without this list does not announce old packs.
    pub fn remember_packs(&self) -> Result<()> {
        self.library.connect()?.execute(
            "INSERT OR IGNORE INTO announced_packs(pack_key,announced_at) SELECT DISTINCT COALESCE(NULLIF(json_extract(payload,'$.packId'),''),json_extract(payload,'$.pack')),?1 FROM samples WHERE COALESCE(NULLIF(json_extract(payload,'$.packId'),''),json_extract(payload,'$.pack'),'')!=''",
            [chrono::Utc::now().timestamp_millis()],
        )?;
        Ok(())
    }
    /// Older syncs wrote one "N sounds added" line without a pack. Name the
    /// packs those sounds belong to (by when they arrived), one line each.
    pub fn split_old_notifications(&self) -> Result<usize> {
        let mut db = self.library.connect()?;
        let old: Vec<(String, i64, Option<i64>)> = db
            .prepare("SELECT id,created_at,read_at FROM notifications WHERE pack='' AND title='New sounds' ORDER BY created_at")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut split = 0;
        for (id, at, read) in old {
            let since: i64 = db.query_row(
                "SELECT COALESCE(MAX(created_at),0) FROM notifications WHERE created_at<?1 AND id!=?2",
                params![at, id],
                |r| r.get(0),
            )?;
            let since = since.max(at - 30 * 60_000);
            let packs: Vec<(String, i64, i64)> = db
                .prepare("SELECT json_extract(payload,'$.pack') AS pack,count(*),(SELECT MIN(json_extract(t.payload,'$.createdAt')) FROM samples t WHERE json_extract(t.payload,'$.pack')=json_extract(s.payload,'$.pack')) FROM samples s WHERE json_extract(payload,'$.source')='cloud' AND json_extract(payload,'$.createdAt')>?1 AND json_extract(payload,'$.createdAt')<=?2 AND COALESCE(json_extract(payload,'$.pack'),'')!='' GROUP BY pack ORDER BY count(*) DESC")?
                .query_map(params![since, at + 60_000], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            if packs.is_empty() {
                continue;
            }
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute("DELETE FROM notifications WHERE id=?1", [&id])?;
            for (i, (pack, count, first)) in packs.iter().enumerate() {
                let title = if *first > since { "New pack arrived" } else { "New sounds" };
                tx.execute(
                    "INSERT INTO notifications VALUES(?1,?2,?3,'',?4,?5,?6)",
                    params![uuid::Uuid::new_v4().to_string(), title, format!("{count} sounds"), pack, at - i as i64, read],
                )?;
            }
            tx.commit()?;
            split += 1;
        }
        Ok(split)
    }
    pub fn notifications(&self, mark_read: bool) -> Result<Value> {
        let _ = self.split_old_notifications();
        let db = self.library.connect()?;
        if mark_read {
            db.execute(
                "UPDATE notifications SET read_at=?1 WHERE read_at IS NULL",
                [chrono::Utc::now().timestamp_millis()],
            )?;
        }
        let mut st=db.prepare("SELECT id,title,body,root_id,pack,created_at,read_at IS NOT NULL FROM notifications ORDER BY created_at DESC LIMIT 100")?;
        let list=st.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"body":r.get::<_,String>(2)?,"rootId":r.get::<_,String>(3)?,"pack":r.get::<_,String>(4)?,"createdAt":r.get::<_,i64>(5)?,"read":r.get::<_,bool>(6)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!(list))
    }
    pub fn packs(&self) -> Result<Value> {
        let db = self.library.connect()?;
        let mut st=db.prepare("SELECT id,name,color,root_id,path,(SELECT count(*) FROM drive_nodes n WHERE n.pack_id=p.id AND n.removed=0 AND n.sample_id IS NOT NULL) AS n FROM pack_catalog p WHERE root_id IN(SELECT id FROM drive_watches WHERE removed=0) ORDER BY name LIMIT 500")?;
        let packs=st.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"color":r.get::<_,String>(2)?,"rootId":r.get::<_,String>(3)?,"path":r.get::<_,String>(4)?,"count":r.get::<_,i64>(5)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!(packs))
    }
}
pub fn valid_sha(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn content_version(file: &DriveFile) -> String {
    if valid_sha(&file.sha256_checksum) {
        file.sha256_checksum.clone()
    } else if !file.md5_checksum.is_empty() {
        file.md5_checksum.clone()
    } else {
        file.version.clone()
    }
}
pub fn validate_id(id: &str) -> Result<()> {
    ensure!(
        (5..=200).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
        "Invalid Google Drive folder/file ID"
    );
    Ok(())
}
pub fn parse_folder(value: &str) -> Result<String> {
    if let Ok(url) = url::Url::parse(value.trim()) {
        ensure!(
            url.scheme() == "https" && url.host_str() == Some("drive.google.com"),
            "Paste a Google Drive folder link"
        );
        let parts: Vec<_> = url.path_segments().into_iter().flatten().collect();
        let index = parts
            .iter()
            .position(|v| *v == "folders")
            .context("This is not a Drive folder link")?;
        let id = parts.get(index + 1).context("Drive folder ID is missing")?;
        validate_id(id)?;
        Ok((*id).into())
    } else {
        validate_id(value.trim())?;
        Ok(value.trim().into())
    }
}
pub fn incoming(library: &Library) -> Result<PathBuf> {
    incoming_at(library, &library.vault_root()?)
}
pub fn incoming_at(library: &Library, root: &Path) -> Result<PathBuf> {
    let dir = root.join(".incoming");
    ensure!(!root.is_symlink() && !dir.is_symlink(), "Unsafe transfer folder");
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir)?;
    ensure!(
        library.is_vault_path(&dir)?,
        "Transfer folder escaped the permanent library"
    );
    Ok(dir)
}

fn source_audit(
    tx: &rusqlite::Transaction<'_>,
    actor: &str,
    action: &str,
    target: &str,
    reason: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO source_audit_outbox VALUES(?1,?2,?3,?4,?5,?6)",
        params![
            uuid::Uuid::new_v4().to_string(),
            actor,
            action,
            target,
            reason,
            chrono::Utc::now().timestamp_millis()
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod old_notification_tests {
    use super::*;

    fn library(dir: &std::path::Path) -> Library {
        Library::open(crate::LibraryConfig {
            data_dir: dir.join("data"),
            music_dir: dir.join("music"),
            min_free_bytes: 0,
        })
        .unwrap()
    }

    #[test]
    fn an_old_sounds_added_line_becomes_one_line_per_pack() {
        let t = tempfile::tempdir().unwrap();
        let library = library(t.path());
        let catalog = Catalog::new(library.clone()).unwrap();
        let db = library.connect().unwrap();
        let add = |id: &str, pack: &str, at: i64| {
            let payload = json!({"id":id,"pack":pack,"source":"cloud","createdAt":at}).to_string();
            db.execute("INSERT INTO samples VALUES(?1,?2,?3,'','cloud',NULL,0,0)", params![id, format!("remote:{id}"), payload]).unwrap();
        };
        add("a1", "Old Pack", 1_000);
        add("a2", "Old Pack", 5_000_000);
        add("b1", "Fresh Pack", 5_000_000);
        add("b2", "Fresh Pack", 5_000_100);
        db.execute("INSERT INTO notifications VALUES('n1','New sounds','3 sounds added to your library','','',5_000_200,7)", []).unwrap();
        assert_eq!(catalog.split_old_notifications().unwrap(), 1);
        let list = catalog.notifications(false).unwrap();
        let lines: Vec<(String, String, String, bool)> = list.as_array().unwrap().iter()
            .map(|n| (n["title"].as_str().unwrap().into(), n["pack"].as_str().unwrap().into(), n["body"].as_str().unwrap().into(), n["read"].as_bool().unwrap()))
            .collect();
        assert_eq!(lines, vec![
            ("New pack arrived".into(), "Fresh Pack".into(), "2 sounds".into(), true),
            ("New sounds".into(), "Old Pack".into(), "1 sounds".into(), true),
        ]);
        // Done once: nothing old is left to split.
        assert_eq!(catalog.split_old_notifications().unwrap(), 0);
    }
}
