//! Prepare catalog thumbnails and small previews on the service, never customer originals.
use crate::{sources::Sources, AppState};
use anyhow::Result;
use serde_json::json;
use sqlx::Row;
use std::time::Duration;
struct Heartbeat(tokio::task::JoinHandle<()>);
impl Drop for Heartbeat {fn drop(&mut self){self.0.abort();}}

pub(crate) async fn enqueue(s: &AppState, id: &str) -> Result<()> {
    sqlx::query("INSERT INTO source_jobs(id,kind,payload) VALUES($1,'preview',$2) ON CONFLICT(id) DO UPDATE SET state='queued',next_attempt=0 WHERE source_jobs.state='complete' AND EXISTS(SELECT 1 FROM media_derivatives WHERE asset_id=$3 AND state='failed')")
        .bind(format!("preview-v4:{id}:{}",sqlx::query_scalar::<_,String>("SELECT version FROM asset_registry WHERE id=$1").bind(id).fetch_optional(&s.db).await?.unwrap_or_default()))
        .bind(json!({"id":id}).to_string()).bind(id).execute(&s.db).await?;
    Ok(())
}

pub(crate) async fn prioritize(s:&AppState,id:&str)->Result<()> {
    enqueue(s,id).await?;
    let payload=json!({"id":id}).to_string();
    sqlx::query("UPDATE source_jobs SET next_attempt=$1 WHERE kind='preview' AND payload=$2 AND state IN ('queued','retry')").bind(-crate::routes::now()).bind(payload).execute(&s.db).await?;Ok(())
}
pub(crate) async fn work_one(s: &AppState) -> Result<bool> {
    work_one_mode(s, false).await
}
pub(crate) async fn work_one_mode(s: &AppState, interactive: bool) -> Result<bool> {
    if !interactive && s.sources.publication_pending(){return Ok(false);}
    let row = sqlx::query("SELECT j.id,j.payload,j.attempts FROM source_jobs j WHERE j.kind='preview' AND (j.state IN ('queued','retry') OR (j.state='running' AND NOT EXISTS(SELECT 1 FROM source_job_leases l WHERE l.job_id=j.id AND l.expires_at>$1))) AND j.next_attempt<=$1 AND ($2=0 OR j.next_attempt<0) ORDER BY j.next_attempt,j.id LIMIT 1")
        .bind(crate::routes::now()).bind(if interactive {1_i64} else {0_i64}).fetch_optional(&s.db).await?;
    let Some(row) = row else { return Ok(false) };
    let job: String = row.try_get("id")?;
    let payload: serde_json::Value = serde_json::from_str(&row.try_get::<String, _>("payload")?)?;
    let id = payload["id"].as_str().unwrap_or("");
    let attempts: i64 = row.try_get("attempts")?;
    let owner=uuid::Uuid::new_v4().to_string();let now=crate::routes::now();
    if sqlx::query("INSERT INTO source_job_leases(job_id,owner,expires_at) VALUES($1,$2,$3) ON CONFLICT(job_id) DO UPDATE SET owner=excluded.owner,expires_at=excluded.expires_at WHERE source_job_leases.expires_at<$4").bind(&job).bind(&owner).bind(now+120000).bind(now).execute(&s.db).await?.rows_affected()==0 {return Ok(false);}
    if sqlx::query("UPDATE source_jobs SET state='running' WHERE id=$1 AND state!='complete'").bind(&job).execute(&s.db).await?.rows_affected()==0 {sqlx::query("DELETE FROM source_job_leases WHERE job_id=$1 AND owner=$2").bind(&job).bind(&owner).execute(&s.db).await?;return Ok(false);}

    let db=s.db.clone();let lease_job=job.clone();let lease_owner=owner.clone();
    let heartbeat=Heartbeat(tokio::spawn(async move{loop{tokio::time::sleep(Duration::from_secs(20)).await;let _=sqlx::query("UPDATE source_job_leases SET expires_at=$1 WHERE job_id=$2 AND owner=$3").bind(crate::routes::now()+120000).bind(&lease_job).bind(&lease_owner).execute(&db).await;}}));
    let published = sqlx::query("SELECT s.analysis_state FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.id=$1 AND s.status='published' AND p.status='published'")
        .bind(id)
        .fetch_optional(&s.db)
        .await?;
    let should_analyze = published.is_some_and(|row| {
        s.config.vps_auth.is_none() || row.get::<String,_>("analysis_state") != "ready"
    });
    let result = if should_analyze {
        async {
            let path = s.sources.preview_on_demand(s, id).await?;
            if s.config.vps_auth.is_some() {
                let _ = tokio::fs::remove_file(path).await;
            } else {
                crate::media_worker::persist(s, id, &path).await?;
            }
            Ok::<_,anyhow::Error>(())
        }.await
    } else {
        Ok(())
    };
    heartbeat.0.abort();
    match result {
        Ok(()) => {
            sqlx::query("UPDATE source_jobs SET state='complete',error='' WHERE id=$1 AND EXISTS(SELECT 1 FROM source_job_leases WHERE job_id=$1 AND owner=$2)")
                .bind(&job).bind(&owner)
                .execute(&s.db)
                .await?;
        }
        Err(e) => {
            sqlx::query("UPDATE source_jobs SET state=$1,attempts=attempts+1,next_attempt=$2,error=$3 WHERE id=$4 AND EXISTS(SELECT 1 FROM source_job_leases WHERE job_id=$4 AND owner=$5)")
                .bind(if attempts>=7 {"failed"} else {"retry"})
                .bind(crate::routes::now()+((30_i64<<attempts.min(7)).min(3600))*1000)
                .bind(e.to_string().chars().take(300).collect::<String>()).bind(&job).bind(&owner).execute(&s.db).await?;
        }
    }
    sqlx::query("DELETE FROM source_job_leases WHERE job_id=$1 AND owner=$2").bind(&job).bind(owner).execute(&s.db).await?;
    Ok(true)
}

/// Scan each metadata page once; never execute two full-catalog INSERT/NOT EXISTS scans.
pub(crate) async fn backfill_page(s:&AppState, cursor:&str)->Result<Option<String>> {
    let rows=sqlx::query("SELECT s.id,a.version,s.analysis_state,d.state AS derivative_state,d.version AS derivative_version FROM samples s JOIN asset_registry a ON a.id=s.id LEFT JOIN media_derivatives d ON d.asset_id=s.id WHERE s.status='published' AND s.id>$1 ORDER BY s.id LIMIT 128")
        .bind(cursor).fetch_all(&s.db).await?;
    if rows.is_empty(){return Ok(None);}
    let next=rows.last().unwrap().get::<String,_>("id");
    let jobs=rows.iter().filter(|r|r.get::<String,_>("analysis_state")!="ready" ||
        (s.config.vps_auth.is_none() &&
        (r.try_get::<Option<String>,_>("derivative_state").ok().flatten().as_deref()!=Some("ready") ||
        r.try_get::<Option<String>,_>("derivative_version").ok().flatten().as_deref()!=Some(r.get::<String,_>("version").as_str())))).map(|r|{
        let id=r.get::<String,_>("id");(format!("preview-v4:{id}:{}",r.get::<String,_>("version")),json!({"id":id}).to_string())
    }).collect::<Vec<_>>();
    if !jobs.is_empty(){
        let mut q=sqlx::QueryBuilder::<sqlx::Any>::new("INSERT INTO source_jobs(id,kind,payload) ");
        q.push_values(&jobs,|mut b,(id,payload)|{b.push_bind(id).push_bind("preview").push_bind(payload);});
        q.push(" ON CONFLICT(id) DO NOTHING");crate::catalog_ingest::execute_pool(&mut q,&s.db).await?;
    }
    Ok(Some(next))
}

pub(crate) fn start(s: AppState) {
    let backfill=s.clone();
    tokio::spawn(async move {
        let mut cursor=String::new();
        loop {
            // New imports already enqueue their own analysis. Let publication finish first.
            if backfill.sources.publication_pending(){tokio::time::sleep(Duration::from_secs(5)).await;continue;}
            match backfill_page(&backfill,&cursor).await {
                Ok(Some(next))=>{cursor=next;tokio::time::sleep(Duration::from_millis(250)).await;},
                Ok(None)=>break,
                Err(error)=>{tracing::warn!(%error,"Catalog audio backfill deferred");tokio::time::sleep(Duration::from_secs(10)).await;}
            }
        }
    });
    for slot in 0..2 {let s=s.clone();
    tokio::spawn(async move {
        // A single background worker leaves one decoding/network slot for a clicked preview.
        loop {
            if !Sources::configured(&s) {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            let result=if slot==1 {work_one_mode(&s,true).await} else {work_one(&s).await};
            match result {
                Ok(true) => {},
                Ok(false) => tokio::time::sleep(Duration::from_millis(300)).await,
                Err(error) => {
                    tracing::warn!(%error, "Media worker job deferred");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    });
    }
}
