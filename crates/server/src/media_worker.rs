//! Worker entry point. API and worker share catalog volume; objects are durable in private Storage.
use crate::{AppState,error::ApiResult};
use axum::{extract::State,Json};use serde_json::{json,Value};use sqlx::Row;
use sha2::{Digest,Sha256};
pub async fn status(State(s):State<AppState>,_: crate::rbac::Staff<crate::rbac::perm::Read>)->ApiResult<Json<Value>>{
 let rows=sqlx::query("SELECT analysis_state,COUNT(*) AS n FROM samples WHERE status='published' GROUP BY analysis_state").fetch_all(&s.db).await?;
 let jobs=sqlx::query("SELECT state,COUNT(*) AS n FROM source_jobs WHERE kind='preview' GROUP BY state").fetch_all(&s.db).await?;
 Ok(Json(json!({"mode":std::env::var("MEDIA_WORKER_MODE").unwrap_or("embedded".into()),"analysis":rows.iter().map(|r|json!({"state":r.get::<String,_>("analysis_state"),"count":r.get::<i64,_>("n")})).collect::<Vec<_>>(),"jobs":jobs.iter().map(|r|json!({"state":r.get::<String,_>("state"),"count":r.get::<i64,_>("n")})).collect::<Vec<_>>()})))
}
pub async fn retry(State(s):State<AppState>,crate::rbac::Staff(actor, ..): crate::rbac::Staff<crate::rbac::perm::JobsManage>)->ApiResult<Json<Value>>{
 let n=sqlx::query("UPDATE source_jobs SET state='queued',attempts=0,next_attempt=0,error='' WHERE kind='preview' AND state IN ('failed','retry')").execute(&s.db).await?.rows_affected();
 crate::admin::audit_now(&s,&actor.sub,"job.retry","preview",json!({"requeued":n}),"Retried failed preview jobs").await?;
 Ok(Json(json!({"ok":true,"requeued":n})))
}
pub async fn run(s:AppState)->anyhow::Result<()> {
 crate::catalog_audio::start(s.clone());
 crate::project_extract::start(s.clone());
 let background=s.clone();tokio::spawn(async move {
  while background.sources.publication_pending(){tokio::time::sleep(std::time::Duration::from_secs(5)).await;}
  crate::covers::start(background.clone());crate::cover_search::start(background.clone());crate::taxonomy_admin::start(background);
 });
 tokio::signal::ctrl_c().await?;Ok(())
}
pub async fn persist(s:&AppState,id:&str,path:&std::path::Path)->anyhow::Result<()> {
 if s.config.supabase_secret_key.is_empty(){return Ok(());}
 let version:String=sqlx::query_scalar("SELECT version FROM asset_registry WHERE id=$1").bind(id).fetch_one(&s.db).await?;
 let bytes=tokio::fs::read(path).await?;let hash=hex::encode(Sha256::digest(&bytes));
 let existing:i64=sqlx::query_scalar("SELECT COUNT(*) FROM media_derivatives WHERE asset_id=$1 AND version=$2 AND sha256=$3 AND state='ready'").bind(id).bind(&version).bind(&hash).fetch_one(&s.db).await?;if existing>0{return Ok(());}
 let key=format!("{id}/{hash}.wav");
 let bucket="samplevault-previews";
 let storage=|method,path:&str|s.http.request(method,format!("{}/storage/v1/{path}",s.config.supabase_url)).header("apikey",&s.config.supabase_secret_key).bearer_auth(&s.config.supabase_secret_key);
 let response=storage(reqwest::Method::GET,&format!("bucket/{bucket}")).send().await?;
 let status=response.status();let body:Value=response.json().await?;
 if status==reqwest::StatusCode::NOT_FOUND || body["code"]=="NoSuchBucket" || body["statusCode"]=="404" {
   let r=storage(reqwest::Method::POST,"bucket").json(&json!({"id":bucket,"name":bucket,"public":false,"file_size_limit":24000000,"allowed_mime_types":["audio/wav"]})).send().await?;
   anyhow::ensure!(r.status().is_success()||r.status()==reqwest::StatusCode::CONFLICT,"Cannot create private preview storage");
 } else {anyhow::ensure!(status.is_success()&&body["public"]==false,"Preview bucket must be private and accessible");}
 let verified:Value=storage(reqwest::Method::GET,&format!("bucket/{bucket}")).send().await?.error_for_status()?.json().await?;anyhow::ensure!(verified["public"]==false,"Preview bucket must be private");
 storage(reqwest::Method::POST,&format!("object/{bucket}/{key}")).header("content-type","audio/wav").header("x-upsert","true").body(bytes).send().await?.error_for_status()?;
 sqlx::query("INSERT INTO media_derivatives(asset_id,version,object_key,sha256,state,updated_at) VALUES($1,$2,$3,$4,'ready',$5) ON CONFLICT(asset_id) DO UPDATE SET version=excluded.version,object_key=excluded.object_key,sha256=excluded.sha256,state='ready',error='',updated_at=excluded.updated_at").bind(id).bind(version).bind(key).bind(hash).bind(crate::routes::now()).execute(&s.db).await?;Ok(())
}
pub async fn restore(s:&AppState,id:&str,path:&std::path::Path)->anyhow::Result<bool>{
 if s.config.supabase_secret_key.is_empty(){return Ok(false);}
 let row=sqlx::query("SELECT d.object_key,d.sha256 FROM media_derivatives d JOIN asset_registry a ON a.id=d.asset_id AND a.version=d.version WHERE d.asset_id=$1 AND d.state='ready'").bind(id).fetch_optional(&s.db).await?;
 let Some(row)=row else{return Ok(false)};let key:String=row.get("object_key");
 let response=s.http.get(format!("{}/storage/v1/object/authenticated/samplevault-previews/{key}",s.config.supabase_url)).header("apikey",&s.config.supabase_secret_key).bearer_auth(&s.config.supabase_secret_key).send().await?;
 if !response.status().is_success(){let status=response.status();let body:Value=response.json().await.unwrap_or_default();if status==reqwest::StatusCode::NOT_FOUND||body["statusCode"]=="404"||body["code"]=="NoSuchKey" {sqlx::query("UPDATE media_derivatives SET state='failed',error='Stored preview missing' WHERE asset_id=$1").bind(id).execute(&s.db).await?;return Ok(false);}anyhow::bail!("Preview storage temporarily unavailable: {status}");}
 let r=response;
 let bytes=crate::sampledrive::bounded_body(r,24*1024*1024).await?;
 anyhow::ensure!(hex::encode(Sha256::digest(&bytes))==row.get::<String,_>("sha256"),"Preview checksum mismatch");
 let temp=path.with_extension(format!("{}.part",uuid::Uuid::new_v4()));tokio::fs::write(&temp,bytes).await?;tokio::fs::rename(temp,path).await?;Ok(true)
}

/// Called only after the published sample/pack check in routes::preview.
pub(crate) async fn signed_preview(s:&AppState,id:&str)->anyhow::Result<Option<String>> {
 if s.config.supabase_secret_key.is_empty(){return Ok(None);}
 let key:Option<String>=sqlx::query_scalar("SELECT d.object_key FROM media_derivatives d JOIN asset_registry a ON a.id=d.asset_id AND a.version=d.version WHERE d.asset_id=$1 AND d.state='ready'").bind(id).fetch_optional(&s.db).await?;
 let Some(key)=key else{return Ok(None)};
 let data:Value=s.http.post(format!("{}/storage/v1/object/sign/samplevault-previews/{key}",s.config.supabase_url)).header("apikey",&s.config.supabase_secret_key).bearer_auth(&s.config.supabase_secret_key).json(&json!({"expiresIn":120})).send().await?.error_for_status()?.json().await?;
 let path=data["signedURL"].as_str().or(data["signedUrl"].as_str()).ok_or_else(||anyhow::anyhow!("Missing signed preview URL"))?;
 let base=url::Url::parse(&s.config.supabase_url)?;
 let signed=if path.starts_with("/object/"){base.join(&format!("/storage/v1{path}"))?}else{base.join(path)?};
 anyhow::ensure!(signed.origin()==base.origin() && signed.path().starts_with("/storage/v1/object/sign/samplevault-previews/"),"Invalid preview storage origin");
 Ok(Some(signed.to_string()))
}
