//! Durable Drive cursor, notification wakeups and subtree work for a single VPS.
use crate::{error::{ApiError,ApiResult}, AppState};
use anyhow::{ensure, Context, Result};
use axum::{extract::State,http::{HeaderMap,StatusCode}, Json};
use samplevault_library::cloud::{content_version, DriveFile, WatchRoot};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use sqlx::Row;
use std::{path::Path, time::Duration};

pub fn enabled(s:&AppState)->bool {
    s.config.owner_pilot || std::env::var("SAMPLEVAULT_PRODUCTION_CATALOG").as_deref()==Ok("1")
}

pub async fn migrate(s:&AppState)->Result<()> {
    ensure!(enabled(s),"Production catalog must be enabled");
    sqlx::raw_sql(include_str!("../migrations/012_production_catalog.sql")).execute(&s.db).await?;
    if s.config.database_url.starts_with("postgres") {
        sqlx::raw_sql("CREATE EXTENSION IF NOT EXISTS pg_trgm;
            CREATE INDEX IF NOT EXISTS catalog_extras_search ON catalog_extras USING GIN (search_text gin_trgm_ops);
            CREATE INDEX IF NOT EXISTS samples_catalog_search ON samples USING GIN ((lower(filename || ' ' || name)) gin_trgm_ops);
            CREATE INDEX IF NOT EXISTS presets_catalog_search ON presets USING GIN ((lower(filename || ' ' || name)) gin_trgm_ops);
            CREATE INDEX IF NOT EXISTS packs_catalog_search ON packs USING GIN ((lower(title)) gin_trgm_ops);
            REVOKE ALL ON catalog_extras,drive_feed,drive_feed_pages,drive_watch_channels,waveform_peak_cache,sample_waveforms,waveform_details,pilot_audio_cache FROM PUBLIC;")
            .execute(&s.db).await?;
    }
    Ok(())
}

pub async fn run(s:AppState)->Result<()> {
    ensure!(enabled(&s),"Production catalog must be enabled");
    let lock=std::fs::OpenOptions::new().create(true).write(true).truncate(false)
        .open(s.config.cloud_data_dir.join("drive-import-worker.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock)?;
    crate::sources::start(s);
    tokio::signal::ctrl_c().await?;
    Ok(())
}

async fn start_token(s:&AppState)->Result<String> {
    let response=s.sources.get(s,"changes/startPageToken",&[("supportsAllDrives","true".into())]).await?;
    Ok(response["startPageToken"].as_str().context("Drive did not return a cursor")?.to_owned())
}
pub(crate) async fn prepare(s:&AppState)->Result<()> {
    let exists:i64=sqlx::query_scalar("SELECT count(*) FROM drive_feed WHERE id='owner'")
        .fetch_one(&s.db).await?;
    if exists>0 {return Ok(())}
    let legacy=s.sources.catalog.library.get_value("drive_changes_cursor")?.filter(|v|!v.is_empty());
    let cursor=if let Some(cursor)=legacy {cursor} else {start_token(s).await?};
    sqlx::query("INSERT INTO drive_feed(id,cursor) VALUES('owner',$1) ON CONFLICT(id) DO NOTHING")
        .bind(cursor).execute(&s.db).await?;
    Ok(())
}

fn callback(s:&AppState)->Option<url::Url> {
    let url=url::Url::parse(&std::env::var("SAMPLEVAULT_DRIVE_WEBHOOK_URL").ok()?).ok()?;
    let api=url::Url::parse(&s.config.public_api_url).ok()?;
    if url.scheme()!="https" || url.origin()!=api.origin() || url.path()!="/v1/drive/notifications"
        || !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() || url.query().is_some() {return None}
    Some(url)
}

async fn renew(s:&AppState,cursor:&str)->Result<()> {
    let Some(url)=callback(s) else {return Ok(())};
    let now=crate::routes::now();
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM drive_watch_channels WHERE expiration>$1 AND resource_id<>''")
        .bind(now+86_400_000).fetch_one(&s.db).await?;
    if count>0{return Ok(())}
    let id=uuid::Uuid::new_v4().to_string();
    let secret=format!("{}{}",uuid::Uuid::new_v4().simple(),uuid::Uuid::new_v4().simple());
    let expiration=now+6*86_400_000;
    sqlx::query("INSERT INTO drive_watch_channels(id,secret_hash,expiration) VALUES($1,$2,$3)")
        .bind(&id).bind(hex::encode(Sha256::digest(secret.as_bytes()))).bind(expiration).execute(&s.db).await?;
    let result=async {
        let response:Value=s.http.post(format!("{}/changes/watch",s.sources.api())).query(&[("pageToken",cursor),("supportsAllDrives","true")])
            .bearer_auth(s.sources.token(s).await?).timeout(Duration::from_secs(12))
            .json(&json!({"id":id,"type":"web_hook","address":url.as_str(),"token":secret,"expiration":expiration.to_string()}))
            .send().await.map_err(|error|error.without_url())?.error_for_status().map_err(|error|error.without_url())?.json().await?;
        let resource=response["resourceId"].as_str().filter(|v|!v.is_empty()).context("Missing watch resource")?;
        let until=response["expiration"].as_str().and_then(|v|v.parse::<i64>().ok()).unwrap_or(expiration);
        sqlx::query("UPDATE drive_watch_channels SET resource_id=$1,expiration=$2 WHERE id=$3")
            .bind(resource).bind(until).bind(&id).execute(&s.db).await?;
        Ok::<_,anyhow::Error>(())
    }.await;
    if result.is_err() {
        sqlx::query("DELETE FROM drive_watch_channels WHERE id=$1").bind(id).execute(&s.db).await?;
    }
    result
}

pub async fn notification(State(s):State<AppState>, headers:HeaderMap)->ApiResult<StatusCode> {
    if !enabled(&s) || callback(&s).is_none() { return Err(ApiError::not_found()); }
    let read=|name:&str| headers.get(name).and_then(|v|v.to_str().ok()).filter(|v|!v.is_empty() && v.len()<256);
    let id=read("x-goog-channel-id").ok_or_else(ApiError::forbidden)?;
    let secret=read("x-goog-channel-token").ok_or_else(ApiError::forbidden)?;
    let res=read("x-goog-resource-id").ok_or_else(ApiError::forbidden)?;
    let state=read("x-goog-resource-state").ok_or_else(ApiError::forbidden)?;
    if !matches!(state,"sync"|"change") {return Err(ApiError::forbidden())}
    let hash=hex::encode(Sha256::digest(secret.as_bytes()));
    let changed=sqlx::query("UPDATE drive_watch_channels SET wake_at=$1 WHERE id=$2 AND secret_hash=$3 AND expiration>$1
        AND (resource_id=$4 OR (resource_id='' AND $5='sync'))")
        .bind(crate::routes::now()).bind(id).bind(hash).bind(res).bind(state).execute(&s.db).await?.rows_affected();
    if changed==0 {return Err(ApiError::forbidden())}
    Ok(StatusCode::NO_CONTENT)
}

async fn enqueue_page(s:&AppState,seq:i64,from:&str,to:&str,events:&Value,checked:i64)->Result<()> {
    let mut tx=s.db.begin().await?;
    let changed=sqlx::query("UPDATE drive_feed SET cursor=$1,sequence=$2,last_checked=$3,retry_after=0,failures=0 WHERE id='owner' AND cursor=$4 AND sequence=$5")
        .bind(to).bind(seq+1).bind(checked).bind(from).bind(seq).execute(&mut *tx).await?.rows_affected();
    ensure!(changed==1,"Drive cursor already advanced");
    if events.as_array().is_some_and(|v|!v.is_empty()) {
        sqlx::query("INSERT INTO drive_feed_pages(feed,sequence,payload) VALUES('owner',$1,$2)")
            .bind(seq+1).bind(events.to_string()).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE drive_watch_channels SET wake_at=0 WHERE wake_at<=$1").bind(checked).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn sync(s:&AppState)->Result<()> {
    let oldest=sqlx::query("SELECT sequence,payload FROM drive_feed_pages WHERE feed='owner' ORDER BY sequence LIMIT 1")
        .fetch_optional(&s.db).await?;
    if let Some(row)=oldest {
        let payload:Value=serde_json::from_str(&row.get::<String,_>("payload"))?;
        s.sources.apply_drive_changes(s,payload.as_array().context("Invalid queued Drive changes")?).await?;
        sqlx::query("DELETE FROM drive_feed_pages WHERE feed='owner' AND sequence=$1")
            .bind(row.get::<i64,_>("sequence")).execute(&s.db).await?;
        return Ok(())
    }
    let row=sqlx::query("SELECT * FROM drive_feed WHERE id='owner'").fetch_one(&s.db).await?;
    let now=crate::routes::now();
    if row.get::<i64,_>("retry_after")>now {return Ok(())}
    let cursor:String=row.get("cursor");
    let wake:Option<i64>=sqlx::query_scalar("SELECT MAX(wake_at) FROM drive_watch_channels WHERE expiration>$1")
        .bind(now).fetch_one(&s.db).await?;
    if wake.unwrap_or(0)==0 && now-row.get::<i64,_>("last_checked")<30_000 {return Ok(())}
    let fields=format!("nextPageToken,newStartPageToken,changes(fileId,removed,file({}))",crate::sources::FIELDS);
    let changes=s.sources.get(s,"changes",&[("pageToken",cursor.clone()),("pageSize","1000".into()),
        ("fields",fields),("includeItemsFromAllDrives","true".into()),("supportsAllDrives","true".into())]).await;
    match changes {
        Ok(changes)=>{
            let next=changes["nextPageToken"].as_str().or_else(||changes["newStartPageToken"].as_str()).context("Drive cursor missing")?;
            ensure!(changes["changes"].is_array(),"Unexpected change feed");
            // Keep a continuation page eligible on the next worker tick.
            let checked=if changes["nextPageToken"].is_string(){0}else{now};
            enqueue_page(s,row.get("sequence"),&cursor,next,&changes["changes"],checked).await?;
            sqlx::query("DELETE FROM drive_watch_channels WHERE expiration<=$1").bind(now).execute(&s.db).await?;
            if let Err(error)=renew(s,next).await {tracing::warn!(%error,"Drive watch deferred; polling remains active");}
        }
        Err(error)=>{
            if error.downcast_ref::<reqwest::Error>().and_then(reqwest::Error::status)==Some(StatusCode::GONE) {
                let next=start_token(s).await?;
                for root in s.sources.catalog.roots()?.into_iter().filter(|r|r.enabled) {
                    s.sources.catalog.update_root(&root.id,"rescan")?;
                    s.sources.restart_scan(&root.id)?;
                }
                enqueue_page(s,row.get("sequence"),&cursor,&next,&json!([]),0).await?;
            } else {
                let attempts=row.get::<i64,_>("failures");
                let delay=(30_000_i64<<attempts.min(5)).min(600_000);
                sqlx::query("UPDATE drive_feed SET failures=failures+1,retry_after=$1 WHERE id='owner'")
                    .bind(now+delay+now%1000).execute(&s.db).await?;
                return Err(error)
            }
        }
    }
    Ok(())
}

pub(crate) async fn enqueue_folder(s:&AppState,root:&WatchRoot,folder:&DriveFile)->Result<()> {
    let id=format!("drive-folder:{}:{}:{}",root.id,folder.id,content_version(folder));
    sqlx::query("INSERT INTO source_jobs(id,kind,payload) VALUES($1,'drive-folder',$2) ON CONFLICT(id) DO NOTHING")
        .bind(id).bind(json!({"root":root.id,"folder":folder.id,"page":""}).to_string()).execute(&s.db).await?;
    Ok(())
}

pub(crate) async fn work_folder(s:&AppState)->Result<()> {
    let row=sqlx::query("SELECT id,payload,attempts FROM source_jobs WHERE kind='drive-folder' AND state IN ('queued','retry') AND next_attempt<=$1 ORDER BY next_attempt,id LIMIT 1")
        .bind(crate::routes::now()).fetch_optional(&s.db).await?;
    let Some(row)=row else{return Ok(())};
    let id:String=row.get("id");
    let mut payload:Value=serde_json::from_str(&row.get::<String,_>("payload"))?;
    let result=async {
        let root=payload["root"].as_str().context("Folder root is missing")?;
        let folder=payload["folder"].as_str().filter(|id| id.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_'||c==b'-')).context("Invalid folder job")?;
        let Some(root)=s.sources.catalog.roots()?.into_iter().find(|r|r.id==root && r.enabled) else {return Ok(None)};
        if s.sources.catalog.context(&root,folder)?.is_none() {return Ok(None)}
        let response=s.sources.get(s,"files",&[("q",format!("'{folder}' in parents and trashed=false")),("pageSize","1000".into()),
            ("pageToken",payload["page"].as_str().unwrap_or("").into()),("supportsAllDrives","true".into()),("includeItemsFromAllDrives","true".into()),
            ("fields",format!("nextPageToken,incompleteSearch,files({})",crate::sources::FIELDS))]).await?;
        ensure!(response["incompleteSearch"]!=true,"Drive folder results are incomplete");
        let files=response["files"].as_array().context("Drive folder is missing")?;
        let managed=s.sources.managed_files(s,&files.iter().filter_map(|f|f["id"].as_str().map(str::to_owned)).collect::<Vec<_>>()).await?;
        for value in files {
            let file=s.sources.resolve_shortcut(s,&root,value.clone()).await?;
            if managed.contains(&file.id) || file.id==root.id {continue}
            let generation=s.sources.scan_generation(&root.id)?.unwrap_or_else(||"incremental".into());
            let fresh=s.sources.catalog.upsert(&root,&file,&generation)?;
            if file.folder() {enqueue_folder(s,&root,&file).await?;}
            else if samplevault_library::audio::validate_audio_extension(Path::new(&file.name)).is_ok(){s.sources.enqueue_publication(&root,&file)?;}
            else if file.name.to_ascii_lowercase().ends_with(".fst"){crate::presets::discover(s,&root,&file,fresh).await?;}
            else if crate::catalog_extras::direct(&file.name){crate::catalog_extras::discover(s,&root,&file).await?;}
            else if crate::covers::image_file(&file.name){crate::covers::discover(s,&root,&file).await?;}
            else if file.zip(){s.sources.route_zip(s,&root,&file).await?;}
        }
        Ok::<_,anyhow::Error>(response["nextPageToken"].as_str().map(str::to_owned))
    }.await;
    match result {
        Ok(next)=>{
            let state=if next.is_some(){"queued"}else{"complete"};
            payload["page"]=json!(next.unwrap_or_default());
            sqlx::query("UPDATE source_jobs SET state=$1,payload=$2,error='',attempts=0,next_attempt=0 WHERE id=$3")
                .bind(state).bind(payload.to_string()).bind(id).execute(&s.db).await?;
        }
        Err(error)=>{
            let attempts=row.get::<i64,_>("attempts")+1;
            sqlx::query("UPDATE source_jobs SET state=$1,error='Drive folder scan failed',attempts=$2,next_attempt=$3 WHERE id=$4")
                .bind(if attempts>=8 {"failed"}else{"retry"}).bind(attempts).bind(crate::routes::now()+(10_000_i64<<attempts.min(5)))
                .bind(id).execute(&s.db).await?;
            tracing::warn!(%error,"Folder page deferred");
        }
    }
    Ok(())
}

pub async fn status(State(s):State<AppState>,_: crate::rbac::Staff<crate::rbac::perm::Read>)->ApiResult<Json<Value>> {
    if !enabled(&s){return Err(ApiError::not_found())}
    let checked:Option<i64>=sqlx::query_scalar("SELECT last_checked FROM drive_feed WHERE id='owner'").fetch_optional(&s.db).await?;
    let pages:i64=sqlx::query_scalar("SELECT count(*) FROM drive_feed_pages").fetch_one(&s.db).await?;
    let folders=sqlx::query("SELECT state,count(*) AS n FROM source_jobs WHERE kind='drive-folder' GROUP BY state").fetch_all(&s.db).await?;
    let counts=folders.into_iter().map(|r|(r.get::<String,_>("state"),json!(r.get::<i64,_>("n")))).collect::<serde_json::Map<_,_>>();
    let watch:i64=sqlx::query_scalar("SELECT COUNT(*) FROM drive_watch_channels WHERE resource_id<>'' AND expiration>$1").bind(crate::routes::now()).fetch_one(&s.db).await?;
    Ok(Json(json!({"lastChecked":checked,"queuedPages":pages,"folders":counts,"watchActive":watch>0,
        "reauthorizationRequired":crate::connections::rejected(&s.config)?})))
}
