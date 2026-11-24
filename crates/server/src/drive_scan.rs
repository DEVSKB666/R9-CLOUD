//! Resumable metadata-first Drive crawl. One failed file/page cannot block sibling folders.
use crate::{
    catalog_ingest::Item,
    sources::{Sources, FIELDS},
    AppState,
};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, OptionalExtension};
use samplevault_library::{
    audio,
    cloud::{DriveFile, WatchRoot},
    Library,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

fn semantic_stamp(file:&DriveFile,context:Value)->String {
    // Content checksum wins over Drive counters/mtime; paths remain significant.
    hex::encode(Sha256::digest(json!([file.id,file.name,file.mime_type,file.parents,samplevault_library::cloud::content_version(file),file.size,file.trashed,context]).to_string()))
}
pub(crate) fn publication_retry_code(code:&str)->bool {
    code.starts_with("08") || matches!(code,"57014"|"57P01"|"57P02"|"57P03"|"53300"|"53400"|"55P03"|"40001"|"40P01")
}
fn matches_legacy_stamp(file:&DriveFile,context:&Value,known:&str)->bool {
    // A legacy commit hash proves every field and path, including the content
    // checksum. Only the irrelevant Drive counter may differ. Never infer a
    // successful commit from a local sample row or a missing checksum.
    let checksum=|v:&str,n|v.len()==n && v.bytes().all(|b|b.is_ascii_hexdigit());
    if !checksum(&file.sha256_checksum,64) && !checksum(&file.md5_checksum,32){return false;}
    let mut old=file.clone();
    if hex::encode(Sha256::digest(json!([old,context]).to_string()))==known{return true;}
    let Ok(version)=file.version.parse::<u64>() else{return false;};
    for previous in version.saturating_sub(16)..version {
        old.version=previous.to_string();
        if hex::encode(Sha256::digest(json!([old,context]).to_string()))==known{return true;}
    }
    false
}
fn queued_stamp(item:&Item,root:&WatchRoot)->Option<String>{
    let file:DriveFile=serde_json::from_value(item.1.clone()).ok()?;
    let parent=item.0.tags.get(1)?;
    if parent!=&root.name && !parent.starts_with(&format!("{}/",root.name)){return None;}
    // Use the immutable queued hierarchy, never a newer node that may have moved
    // while the PostgreSQL publication was running.
    Some(semantic_stamp(&file,json!([format!("{parent}/{}",item.0.filename),item.0.pack,item.2])))
}

pub(crate) fn schema(lib: &Library) -> Result<()> {
    lib.connect()?.execute_batch("CREATE TABLE IF NOT EXISTS drive_publications(root_id TEXT NOT NULL,file_id TEXT NOT NULL,payload TEXT NOT NULL,stamp TEXT NOT NULL,next_attempt INTEGER NOT NULL DEFAULT 0,error TEXT NOT NULL DEFAULT '',PRIMARY KEY(root_id,file_id));CREATE TABLE IF NOT EXISTS drive_scan_runs(root_id TEXT PRIMARY KEY,generation TEXT NOT NULL,started_at INTEGER NOT NULL);CREATE TABLE IF NOT EXISTS drive_scan_pages(root_id TEXT NOT NULL,folder_id TEXT NOT NULL,page TEXT NOT NULL DEFAULT '',done INTEGER NOT NULL DEFAULT 0,next_attempt INTEGER NOT NULL DEFAULT 0,error TEXT NOT NULL DEFAULT '',PRIMARY KEY(root_id,folder_id));CREATE TABLE IF NOT EXISTS drive_shortcuts(root_id TEXT NOT NULL,shortcut_id TEXT NOT NULL,target_id TEXT NOT NULL,parents TEXT NOT NULL,PRIMARY KEY(root_id,shortcut_id));")?;
    Ok(())
}
impl Sources {
    pub(crate) fn migrate_legacy_publications(&self)->Result<usize>{
        let mut db=self.catalog.library.connect()?;
        let mut updates=Vec::new();
        {
            let mut st=db.prepare("SELECT p.root_id,p.file_id,p.payload,p.stamp,k.value,w.name FROM drive_publications p JOIN settings k ON k.key='drive-published-v3:'||p.root_id||':'||p.file_id JOIN drive_watches w ON w.id=p.root_id WHERE w.enabled=1 AND w.removed=0")?;
            let mut rows=st.query([])?;
            while let Some(row)=rows.next()?{
                let payload:String=row.get(2)?;let Ok(item)=serde_json::from_str::<Item>(&payload) else{continue;};
                let Ok(file)=serde_json::from_value::<DriveFile>(item.1.clone()) else{continue;};
                let Some(parent)=item.0.tags.get(1) else{continue;};let name:String=row.get(5)?;
                if parent!=&name && !parent.starts_with(&format!("{name}/")){continue;}
                let context=json!([format!("{parent}/{}",item.0.filename),item.0.pack,item.2]);
                let known:String=row.get(4)?;
                let queued:String=row.get(3)?;let stamp=semantic_stamp(&file,context.clone());
                let legacy=hex::encode(Sha256::digest(json!([file,context]).to_string()));
                if (queued==stamp || queued==legacy) && matches_legacy_stamp(&file,&context,&known){
                    updates.push((row.get::<_,String>(0)?,row.get::<_,String>(1)?,queued,known,stamp));
                }
            }
        }
        let tx=db.transaction()?;let mut count=0;
        for (root,file,queued,known,stamp) in updates {
            if tx.execute("UPDATE settings SET value=?1 WHERE key=?2 AND value=?3",params![stamp,format!("drive-published-v3:{root}:{file}"),known])?==1 {
                count+=tx.execute("DELETE FROM drive_publications WHERE root_id=?1 AND file_id=?2 AND stamp=?3",params![root,file,queued])?;
            }
        }
        tx.commit()?;Ok(count)
    }
    pub(crate) async fn resolve_shortcut(
        &self,
        s: &AppState,
        root: &WatchRoot,
        mut value: Value,
    ) -> Result<DriveFile> {
        let parents = value["parents"].clone();
        let mut seen = HashSet::new();
        let mut aliases = vec![];
        for _ in 0..8 {
            if value["mimeType"] != "application/vnd.google-apps.shortcut" {
                let file: DriveFile = serde_json::from_value(value)?;
                for alias in aliases {
                    self.catalog.library.connect()?.execute("INSERT INTO drive_shortcuts(root_id,shortcut_id,target_id,parents) VALUES(?1,?2,?3,?4) ON CONFLICT(root_id,shortcut_id) DO UPDATE SET target_id=excluded.target_id,parents=excluded.parents",params![root.id,alias,file.id,parents.to_string()])?;
                }
                return Ok(file);
            }
            let id = value["id"]
                .as_str()
                .context("Shortcut ID missing")?
                .to_owned();
            ensure!(seen.insert(id.clone()), "Drive shortcut cycle");
            aliases.push(id.clone());
            if value["shortcutDetails"]["targetId"].as_str().is_none() {
                value = self
                    .get(
                        s,
                        &format!("files/{id}"),
                        &[
                            ("fields", FIELDS.into()),
                            ("supportsAllDrives", "true".into()),
                        ],
                    )
                    .await?;
            }
            let target = value["shortcutDetails"]["targetId"]
                .as_str()
                .context("Shortcut target is unavailable")?;
            samplevault_library::cloud::validate_id(target)?;
            value = self
                .get(
                    s,
                    &format!("files/{target}"),
                    &[
                        ("fields", FIELDS.into()),
                        ("supportsAllDrives", "true".into()),
                    ],
                )
                .await?;
            ensure!(value["trashed"] != true, "Shortcut target was trashed");
            value["parents"] = parents.clone();
        }
        anyhow::bail!("Drive shortcut chain is too deep")
    }
    pub(crate) fn shortcut_parents(&self, root: &str, target: &str) -> Result<Option<Vec<String>>> {
        let v: Option<String> = self
            .catalog
            .library
            .connect()?
            .query_row(
                "SELECT parents FROM drive_shortcuts WHERE root_id=?1 AND target_id=?2 LIMIT 1",
                params![root, target],
                |r| r.get(0),
            )
            .optional()?;
        v.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }
    pub(crate) fn import_progress(&self, root: &str) -> Result<Value> {
        let db = self.catalog.library.connect()?;
        let (total,done,errors):(i64,i64,i64)=db.query_row("SELECT count(*),COALESCE(sum(done),0),COALESCE(sum(CASE WHEN error!='' THEN 1 ELSE 0 END),0) FROM drive_scan_pages WHERE root_id=?1",[root],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        let pending: i64 = db.query_row(
            "SELECT count(*) FROM drive_publications WHERE root_id=?1",
            [root],
            |r| r.get(0),
        )?;
        let failed: i64 = db.query_row(
            "SELECT count(*) FROM drive_publications WHERE root_id=?1 AND error!=''",
            [root],
            |r| r.get(0),
        )?;
        Ok(
            json!({"failedPublication":failed,"pendingPublication":pending,"foldersTotal":total,"foldersDone":done,"failedPages":errors,"pendingFolders":total-done,"method":"resumable-metadata-batch-v1"}),
        )
    }
    pub(crate) fn restart_scan(&self, root: &str) -> Result<()> {
        let mut db = self.catalog.library.connect()?;
        let tx = db.transaction()?;
        tx.execute("DELETE FROM drive_scan_pages WHERE root_id=?1", [root])?;
        tx.execute("DELETE FROM drive_scan_runs WHERE root_id=?1", [root])?;
        tx.commit()?;
        Ok(())
    }
    fn publication_stamp(&self, root: &WatchRoot, file: &DriveFile) -> Result<(String, String)> {
        // Use source hierarchy, never projected tags or merged display metadata.
        let context: Option<(String, String, String)> = self.catalog.library.connect()?.query_row(
            "SELECT path,pack,pack_id FROM drive_nodes WHERE root_id=?1 AND file_id=?2 AND removed=0",
            params![root.id,file.id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        ).optional()?;
        Ok((
            format!("drive-published-v3:{}:{}", root.id, file.id),
            semantic_stamp(file,serde_json::to_value(context)?),
        ))
    }
    pub(crate) async fn scan_root(&self, s: &AppState, root: &WatchRoot) -> Result<u64> {
        let generation = {
            let mut db = self.catalog.library.connect()?;
            let tx = db.transaction()?;
            let created=tx.execute("INSERT OR IGNORE INTO drive_scan_runs(root_id,generation,started_at) VALUES(?1,?2,?3)",params![root.id,uuid::Uuid::new_v4().to_string(),crate::routes::now()])?;
            if created > 0 {
                tx.execute("DELETE FROM drive_scan_pages WHERE root_id=?1", [&root.id])?;
                tx.execute(
                    "UPDATE drive_watches SET initialized=0 WHERE id=?1",
                    [&root.id],
                )?;
            }
            tx.execute(
                "INSERT OR IGNORE INTO drive_scan_pages(root_id,folder_id) VALUES(?1,?1)",
                [&root.id],
            )?;
            let value: String = tx.query_row(
                "SELECT generation FROM drive_scan_runs WHERE root_id=?1",
                [&root.id],
                |r| r.get(0),
            )?;
            tx.commit()?;
            value
        };
        let managed:HashSet<String>=sqlx::query("SELECT drive_file_id AS id FROM drive_archive_entries WHERE drive_file_id!='' UNION SELECT drive_id AS id FROM drive_extract_folders WHERE logical_key NOT LIKE 'pack-v4:%' AND logical_key!='pack-root-v4'").fetch_all(&s.db).await?.iter().map(|r|r.get("id")).collect();
        let start = Instant::now();
        let mut changed = 0;
        loop {
            let pages = {
                let db = self.catalog.library.connect()?;
                let mut st=db.prepare("SELECT folder_id,page FROM drive_scan_pages WHERE root_id=?1 AND done=0 AND next_attempt<=?2 ORDER BY rowid LIMIT 4")?;
                let rows = st
                    .query_map(params![root.id, crate::routes::now()], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            if pages.is_empty() {
                break;
            }
            let responses =
                futures_util::future::join_all(pages.iter().map(|(folder, page)| async move {
                    if folder.starts_with("@retry:") {
                        return Ok(json!({"files":[serde_json::from_str::<Value>(page)?]}));
                    }
                    self.get(
                        s,
                        "files",
                        &[
                            ("q", format!("'{folder}' in parents and trashed=false")),
                            (
                                "fields",
                                format!("nextPageToken,incompleteSearch,files({FIELDS})"),
                            ),
                            ("pageSize", "1000".into()),
                            ("pageToken", page.clone()),
                            ("supportsAllDrives", "true".into()),
                            ("includeItemsFromAllDrives", "true".into()),
                        ],
                    )
                    .await
                }))
                .await;
            for ((folder, _), response) in pages.into_iter().zip(responses) {
                let result:Result<()>=async {
     let data=response?;ensure!(data["incompleteSearch"]!=true,"Drive returned incompleteSearch; page retained for retry");
     let mut pending:Vec<(Item,String)>=vec![];let mut stamps=vec![];let mut failed=vec![];let mut folders=vec![];
     for value in data["files"].as_array().context("Drive folder response is invalid")? {
      let one:Result<()>=async {
       let file=self.resolve_shortcut(s,root,value.clone()).await?;
       if managed.contains(&file.id)||file.id==root.id{return Ok(());}
       if file.folder(){
        let queued:bool=self.catalog.library.connect()?.query_row("SELECT EXISTS(SELECT 1 FROM drive_scan_pages WHERE root_id=?1 AND folder_id=?2)",params![root.id,file.id],|r|r.get(0))?;
        if queued {self.catalog.library.connect()?.execute("UPDATE drive_nodes SET generation=?1 WHERE root_id=?2 AND file_id=?3",params![generation,root.id,file.id])?;return Ok(());}
       }
       let fresh=self.catalog.upsert(root,&file,&generation)?;
       if file.folder(){self.catalog.library.connect()?.execute("INSERT OR IGNORE INTO drive_scan_pages(root_id,folder_id) VALUES(?1,?2)",params![root.id,file.id])?;}
       let (key,stamp)=self.publication_stamp(root,&file)?;
       if self.catalog.library.get_value(&key)?.as_deref()==Some(stamp.as_str()){return Ok(());}
       if file.folder(){folders.push(file.clone());}
       else if audio::validate_audio_extension(std::path::Path::new(&file.name)).is_ok(){
        let id=self.catalog.sample_source_id(root,&file.id)?.context("Missing indexed audio")?;
        let sample=self.catalog.library.record(&id)?.sample;let identity=sample.pack_id.clone();
        pending.push(((sample,serde_json::to_value(&file)?,identity,file.id.clone()),stamp));if fresh{changed+=1;}return Ok(());
       }else if file.name.to_ascii_lowercase().ends_with(".fst"){crate::presets::discover(s,root,&file,fresh).await?;}
       else if crate::catalog_extras::direct(&file.name){crate::catalog_extras::discover(s,root,&file).await?;}
       else if crate::covers::image_file(&file.name){crate::covers::discover(s,root,&file).await?;}
       else if file.zip(){self.route_zip(s,root,&file).await?;}
       stamps.push((key,stamp));Ok(())
      }.await;
      if let Err(e)=one {
       let error=format!("{}: {e:#}",value["name"].as_str().unwrap_or("file"));
       if folder.starts_with("@retry:"){failed.push(error);}else{
        let id=value["id"].as_str().context("Failed Drive entry has no ID")?;
        self.catalog.library.connect()?.execute("INSERT INTO drive_scan_pages(root_id,folder_id,page,next_attempt,error) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(root_id,folder_id) DO UPDATE SET done=0,page=excluded.page,next_attempt=excluded.next_attempt,error=excluded.error",params![root.id,format!("@retry:{id}"),value.to_string(),crate::routes::now()+10000,error])?;
       }
      }
     }
     folder_categories(s,root,&folders).await?;
     let mut db=self.catalog.library.connect()?;let tx=db.transaction()?;
     for (item,stamp) in pending {
      tx.execute("INSERT INTO drive_publications(root_id,file_id,payload,stamp) VALUES(?1,?2,?3,?4) ON CONFLICT(root_id,file_id) DO UPDATE SET payload=excluded.payload,stamp=excluded.stamp,next_attempt=0,error='' WHERE drive_publications.stamp!=excluded.stamp",params![root.id,item.3,serde_json::to_string(&item)?,stamp])?;
     }
     for (k,v) in stamps {tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![k,v])?;}
     tx.commit()?;
     ensure!(failed.is_empty(),"{}",failed.join("; "));
     let next=data["nextPageToken"].as_str().filter(|s|!s.is_empty());
     self.catalog.library.connect()?.execute("UPDATE drive_scan_pages SET page=?1,done=?2,next_attempt=0,error='' WHERE root_id=?3 AND folder_id=?4",params![next.unwrap_or(""),next.is_none(),root.id,folder])?;
     Ok(())
    }.await;
                if let Err(e) = result {
                    let error = format!("{e:#}").chars().take(1000).collect::<String>();
                    self.catalog.library.connect()?.execute("UPDATE drive_scan_pages SET next_attempt=?1,error=?2 WHERE root_id=?3 AND folder_id=?4",params![crate::routes::now()+10000,error,root.id,folder])?;
                    self.catalog.mark_error(&root.id, &error)?;
                    tracing::warn!(root=%root.id,"Drive page retained for retry; continuing other folders");
                }
            }
            if start.elapsed() > Duration::from_secs(20) {
                break;
            }
        }
        let progress = self.import_progress(&root.id)?;
        if progress["pendingFolders"] == 0 {
            crate::drive_extract::refresh_catalog(s, root, &generation).await?;
            self.catalog.finish_scan(&root.id, &generation)?;
            self.hide_removed(s, &root.id).await?;
            crate::presets::reconcile_root(s, &root.id, None).await?;
            crate::catalog_extras::reconcile_root(s,&root.id).await?;
            self.catalog
                .library
                .connect()?
                .execute("DELETE FROM drive_scan_runs WHERE root_id=?1", [&root.id])?;
        } else {
            let ready:bool=self.catalog.library.connect()?.query_row("SELECT EXISTS(SELECT 1 FROM drive_scan_pages WHERE root_id=?1 AND done=0 AND next_attempt<=?2)",params![root.id,crate::routes::now()],|r|r.get(0))?;
            if ready {
                self.wake.notify_one();
            }
        }
        self.work_publications(s).await?;
        Ok(changed)
    }
}

pub(crate) async fn folder_categories(
    s: &AppState,
    root: &WatchRoot,
    folders: &[DriveFile],
) -> Result<()> {
    for batch in folders.chunks(128) {
        let mut q = sqlx::QueryBuilder::<sqlx::Any>::new(
            "WITH incoming(id,parent_id,name,created_at) AS (",
        );
        q.push_values(batch, |mut b, file| {
            let id = hex::encode(Sha256::digest(format!("category:{}:{}", root.id, file.id)));
            let parent = file
                .parents
                .first()
                .filter(|p| *p != &root.id)
                .map(|p| hex::encode(Sha256::digest(format!("category:{}:{p}", root.id))));
            b.push_bind(id)
                .push_bind(parent)
                .push_bind(&file.name)
                .push("CAST(")
                .push_bind_unseparated(crate::routes::now())
                .push_unseparated(" AS BIGINT)");
        });
        q.push(") INSERT INTO categories(id,parent_id,name,created_at) SELECT i.id,CASE WHEN EXISTS(SELECT 1 FROM categories c WHERE c.id=i.parent_id) THEN i.parent_id ELSE NULL END,i.name,i.created_at FROM incoming i WHERE 1=1 ON CONFLICT(id) DO UPDATE SET parent_id=excluded.parent_id,name=excluded.name WHERE categories.parent_id IS DISTINCT FROM excluded.parent_id OR categories.name IS DISTINCT FROM excluded.name");
        crate::catalog_ingest::execute_pool(&mut q, &s.db).await?;
    }
    Ok(())
}

impl Sources {
    pub(crate) async fn work_publications(&self, s: &AppState) -> Result<bool> {
        let Ok(_guard) = self.ingestion.try_lock() else {
            return Ok(false);
        };
        let jobs = {
            let db = self.catalog.library.connect()?;
            let mut st=db.prepare("SELECT p.root_id,p.file_id,p.payload,p.stamp FROM drive_publications p JOIN drive_watches w ON w.id=p.root_id WHERE w.enabled=1 AND w.removed=0 AND p.next_attempt<=?1 ORDER BY CASE WHEN EXISTS(SELECT 1 FROM settings k WHERE k.key IN ('drive-published-v2:'||p.root_id||':'||p.file_id,'drive-published-v3:'||p.root_id||':'||p.file_id)) THEN 1 ELSE 0 END,p.rowid LIMIT 128")?;
            let rows = st
                .query_map([crate::routes::now()], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        if jobs.is_empty() {
            return Ok(false);
        }
        let roots = self.catalog.roots()?;
        for root in roots.iter().filter(|r| r.enabled) {
            let rows = jobs.iter().filter(|r| r.0 == root.id).collect::<Vec<_>>();
            if rows.is_empty() {
                continue;
            }
            let mut groups = std::collections::VecDeque::from([rows.clone()]);
            tracing::info!(items=rows.len(),"Publishing queued Drive metadata");
            while let Some(rows) = groups.pop_front() {
                let items = rows
                    .iter()
                    .map(|r| serde_json::from_str::<Item>(&r.2))
                    .collect::<serde_json::Result<Vec<_>>>()?;
                let published=tokio::time::timeout(Duration::from_secs(30), self.publish_batch(s, root, &items)).await;
                let timed_out=published.is_err();
                match published.unwrap_or_else(|_| Err(anyhow::anyhow!("Metadata group timed out; retained for retry"))) {
                    Ok(()) => {
                        let stamps=items.iter().map(|item|queued_stamp(item,root)).collect::<Vec<_>>();
                        let mut db = self.catalog.library.connect()?;
                        let tx = db.transaction()?;
                        for (row,stamp) in rows.into_iter().zip(stamps) {
                            tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![format!("drive-published-v3:{}:{}",row.0,row.1),stamp.as_ref().unwrap_or(&row.3)])?;
                            tx.execute("DELETE FROM drive_publications WHERE root_id=?1 AND file_id=?2 AND stamp=?3",params![row.0,row.1,row.3])?;
                        }
                        tx.commit()?;
                        tracing::info!("Acknowledged Drive metadata group");
                    }
                    Err(error) => {
                        let transport = timed_out || error
                            .downcast_ref::<sqlx::Error>()
                            .is_some_and(|e| e.as_database_error().map(|db| db.code().is_some_and(|c|publication_retry_code(&c))).unwrap_or(true));
                        if rows.len() > 1 && !transport {
                            let half = rows.len() / 2;
                            groups.push_back(rows[..half].to_vec());
                            groups.push_back(rows[half..].to_vec());
                            continue;
                        }
                        // Isolate invalid items; a provider/database outage backs off the whole group.
                        let error = format!("{error:#}").chars().take(1000).collect::<String>();
                        let mut db = self.catalog.library.connect()?;
                        let tx = db.transaction()?;
                        for row in rows {
                            tx.execute("UPDATE drive_publications SET next_attempt=?1,error=?2 WHERE root_id=?3 AND file_id=?4 AND stamp=?5",params![crate::routes::now()+10000,error,row.0,row.1,row.3])?;
                        }
                        tx.commit()?;
                        tracing::warn!(root=%root.id,"Metadata publication deferred; healthy items continue");
                    }
                }
            }
        }
        Ok(true)
    }
}
pub(crate) fn start(s: AppState) {
    let repair = (|| -> Result<()> {
        if s.sources
            .catalog
            .library
            .get_value("metadata_ingest_v1")?
            .as_deref()
            != Some("1")
        {
            for root in s.sources.catalog.roots()?.iter().filter(|r| r.enabled) {
                s.sources.catalog.update_root(&root.id, "rescan")?;
                s.sources.restart_scan(&root.id)?;
            }
            s.sources
                .catalog
                .library
                .set_value("metadata_ingest_v1", "1")?;
        }
        Ok(())
    })();
    if let Err(error) = repair {
        tracing::warn!(%error,"Initial metadata repair deferred");
    }
    match s.sources.migrate_legacy_publications(){Ok(count)=>tracing::info!(count,"Migrated checksum-proven legacy publication acknowledgements"),Err(_)=>tracing::warn!("Legacy publication migration deferred; normal verification retained")}
    tokio::spawn(async move {
        loop {
            match s.sources.work_publications(&s).await {
                Ok(true) => {}
                Ok(false) => tokio::time::sleep(Duration::from_millis(300)).await,
                Err(error) => {
                    tracing::warn!(%error,"Metadata publication worker deferred");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    });
}

impl Sources {
    pub(crate) fn scan_generation(&self, root: &str) -> Result<Option<String>> {
        Ok(self
            .catalog
            .library
            .connect()?
            .query_row(
                "SELECT generation FROM drive_scan_runs WHERE root_id=?1",
                [root],
                |r| r.get(0),
            )
            .optional()?)
    }
    pub(crate) async fn managed_files(&self, s: &AppState, files: &[String]) -> Result<HashSet<String>> {
        let mut managed = HashSet::new();
        for batch in files.chunks(crate::sources::SOURCE_FILE_BATCH) {
            // Limit both tables before UNION. The Drive feed is usually empty.
            let slots = crate::sources::file_parameters(1, batch.len());
            let sql = format!("SELECT drive_file_id AS id FROM drive_archive_entries WHERE drive_file_id IN ({slots}) UNION SELECT drive_id AS id FROM drive_extract_folders WHERE drive_id IN ({slots}) AND logical_key NOT LIKE 'pack-v4:%' AND logical_key!='pack-root-v4'");
            let mut query = sqlx::query_scalar::<_, String>(&sql);
            for id in batch {
                query = query.bind(id);
            }
            managed.extend(query.fetch_all(&s.db).await?);
        }
        Ok(managed)
    }
    pub(crate) fn enqueue_publication(&self, root: &WatchRoot, file: &DriveFile) -> Result<()> {
        let (key, stamp) = self.publication_stamp(root, file)?;
        if let Some(known)=self.catalog.library.get_value(&key)? {
            if known==stamp{return Ok(());}
            let context:Option<(String,String,String)>=self.catalog.library.connect()?.query_row("SELECT path,pack,pack_id FROM drive_nodes WHERE root_id=?1 AND file_id=?2 AND removed=0",params![root.id,file.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
            if let Some(context)=context {
                if matches_legacy_stamp(file,&serde_json::to_value(context)?,&known) && self.catalog.library.connect()?.execute("UPDATE settings SET value=?1 WHERE key=?2 AND value=?3",params![stamp,key,known])?==1{return Ok(());}
            }
        }
        let id = self
            .catalog
            .sample_source_id(root, &file.id)?
            .context("Missing indexed audio")?;
        let sample = self.catalog.library.record(&id)?.sample;
        let identity = sample.pack_id.clone();
        let item = (
            sample,
            serde_json::to_value(file)?,
            identity,
            file.id.clone(),
        );
        self.catalog.library.connect()?.execute("INSERT INTO drive_publications(root_id,file_id,payload,stamp) VALUES(?1,?2,?3,?4) ON CONFLICT(root_id,file_id) DO UPDATE SET payload=excluded.payload,stamp=excluded.stamp,next_attempt=0,error='' WHERE drive_publications.stamp!=excluded.stamp",params![root.id,file.id,serde_json::to_string(&item)?,stamp])?;
        Ok(())
    }
}
