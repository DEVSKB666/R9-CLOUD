//! Stable, evidence-based facets; manual metadata remains authoritative.
use crate::{AppState,error::ApiResult};
use axum::{extract::State,Json};use serde_json::{json,Value};use sqlx::Row;use sha2::{Digest,Sha256};
fn category_id(kind:&str,label:&str)->String{hex::encode(Sha256::digest(format!("taxonomy-v1:{kind}:{}",r9_cloud_library::taxonomy::words(label)).as_bytes()))}
pub async fn status(State(s):State<AppState>,_: crate::rbac::Staff<crate::rbac::perm::Read>)->ApiResult<Json<Value>>{
 let n:i64=sqlx::query_scalar("SELECT COUNT(*) FROM asset_metadata_base WHERE payload NOT LIKE '%\"taxonomyVersion\":1%'").fetch_one(&s.db).await?;Ok(Json(json!({"pending":n,"version":1})))
}
pub async fn reconcile(State(s):State<AppState>,crate::rbac::Staff(actor, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>)->ApiResult<Json<Value>>{
 let n=work(&s).await?;let removed=cleanup(&s).await?;
 crate::admin::audit_now(&s,&actor.sub,"taxonomy.reconcile","categories",json!({"updated":n,"removed":removed}),"Reconciled catalog taxonomy").await?;
 Ok(Json(json!({"updated":n,"removed":removed})))
}
pub async fn enrich(s:&AppState,id:&str,mut value:Value)->anyhow::Result<()> {
 let source=format!("{}/{}/{}",value["pack"].as_str().unwrap_or(""),value["folderPath"].as_str().unwrap_or(""),value["filename"].as_str().unwrap_or(""));
 let c=r9_cloud_library::taxonomy::classify(&source);let words=r9_cloud_library::taxonomy::words(&source);
 let mut labels=vec![];
 if let Some(g)=&c.genre.value{labels.push(("Genre",g.clone()));value["genre"]=json!(g);}
 if let Some(i)=&c.instrument.value{labels.push(("Instrument",i.clone()));value["instrument"]=json!(i);}
 let mut tags=value["tags"].as_array().cloned().unwrap_or_default();
 for (label,aliases) in [
 ("Kick",&["kick","kicks","bd"][..]),("Snare",&["snare","snares"][..]),("Clap",&["clap","claps"][..]),("Closed Hat",&["closed hat","closed hats","chh"][..]),("Open Hat",&["open hat","open hats","ohh"][..]),("Hi Hat",&["hihat","hi hat","hats"][..]),("Cymbal",&["cymbal","cymbals","crash","ride"][..]),("Tom",&["tom","toms"][..]),("Shaker",&["shaker"][..]),("Tambourine",&["tambourine"][..]),("Foley",&["foley"][..]),("Piano",&["piano"][..]),("Guitar",&["guitar"][..]),("Synth",&["synth"][..]),("Pad",&["pad","pads"][..]),("Lead",&["lead","leads"][..]),("Arp",&["arp","arpeggio"][..]),("Vocal",&["vocal","vox","vocal chop"][..]),("Bass",&["bass","808","sub"][..]),("Riser",&["riser","uplifter"][..]),("Impact",&["impact","impacts"][..]),("Downlifter",&["downlifter"][..]),("Drum Fill",&["fill","fills"][..]),("Atmosphere",&["atmosphere","ambience"][..])]{
 if aliases.iter().any(|a|words.contains(&format!(" {a} "))){labels.push(("Sound",label.into()));let tag=json!(label);if !tags.contains(&tag){tags.push(tag);}}
 }
 if words.contains(" one shot ")||words.contains(" oneshot "){value["kind"]=json!("One-shot");}
 else if words.contains(" loop ")||words.contains(" loops "){value["kind"]=json!("Loop");}
 if let Some(kind)=value["kind"].as_str(){labels.push(("Type",kind.into()));}
 let mut ids=value["categoryIds"].as_array().cloned().unwrap_or_default();
 for (kind,label) in labels {
 let parent=category_id("root",kind);let id=category_id(kind,&label);
 for (key,name,p) in [(&parent,kind,None),(&id,label.as_str(),Some(parent.as_str()))]{sqlx::query("INSERT INTO categories(id,parent_id,name,created_at) VALUES($1,$2,$3,$4) ON CONFLICT(id) DO NOTHING").bind(key).bind(p).bind(name).bind(crate::routes::now()).execute(&s.db).await?;}
 if !ids.contains(&json!(id)){ids.push(json!(id));}
 }
 value["categoryIds"]=json!(ids);value["tags"]=json!(tags.into_iter().take(64).collect::<Vec<_>>());value["classification"]=serde_json::to_value(c)?;value["taxonomyVersion"]=json!(1);
 crate::metadata::record_base(s,id,&value).await?;crate::metadata::sync_asset(s,id).await?;Ok(())
}
pub async fn work(s:&AppState)->anyhow::Result<usize>{
 let rows=sqlx::query("SELECT b.asset_id,b.payload FROM asset_metadata_base b JOIN asset_registry a ON a.id=b.asset_id JOIN packs p ON p.id=a.pack_id WHERE p.status='published' AND b.payload NOT LIKE '%\"taxonomyVersion\":1%' LIMIT 40").fetch_all(&s.db).await?;
 for row in &rows{enrich(s,&row.get::<String,_>("asset_id"),serde_json::from_str(&row.get::<String,_>("payload"))?).await?;}Ok(rows.len())
}
/// Sort what is new. Most of the time nothing is, and finding that out reads every sound.
pub(crate) async fn work_when_changed(s:&AppState,watch:&mut crate::sources::CatalogWatch)->anyhow::Result<()>{
 if let Some(clock)=watch.changed(s).await?{if work(s).await?==0{watch.done(clock);}}
 Ok(())
}
pub async fn cleanup(s:&AppState)->anyhow::Result<usize>{
 let rows=sqlx::query("SELECT id,parent_id,name FROM categories ORDER BY created_at,id").fetch_all(&s.db).await?;
 let mut names:std::collections::HashMap<(Option<String>,String),String>=std::collections::HashMap::new();let mut aliases=std::collections::HashMap::new();
 for r in &rows{let id:String=r.get("id");let key=(r.get::<Option<String>,_>("parent_id"),r9_cloud_library::taxonomy::words(&r.get::<String,_>("name")));if let Some(first)=names.get(&key){aliases.insert(id,first.clone());}else{names.insert(key,id);}}
 let mut touched=std::collections::HashSet::new();
 let mut referenced=std::collections::HashSet::new();
 for table in ["asset_metadata_base","asset_metadata_effective"]{for row in sqlx::query(&format!("SELECT asset_id,payload FROM {table}")).fetch_all(&s.db).await?{let mut v:Value=serde_json::from_str(&row.get::<String,_>("payload"))?;if let Some(ids)=v["categoryIds"].as_array_mut(){for id in ids.iter_mut(){if let Some(old)=id.as_str(){if let Some(new)=aliases.get(old){*id=json!(new);}}}ids.sort_by_key(|v|v.to_string());ids.dedup();for id in ids.iter().filter_map(Value::as_str){referenced.insert(id.to_owned());}if v.to_string()!=row.get::<String,_>("payload") {let asset:String=row.get("asset_id");touched.insert(asset.clone());sqlx::query(&format!("UPDATE {table} SET payload=$1 WHERE asset_id=$2 AND payload=$3")).bind(v.to_string()).bind(asset).bind(row.get::<String,_>("payload")).execute(&s.db).await?;}}}}
 for row in sqlx::query("SELECT logical_key,value FROM metadata_overrides WHERE field='categoryIds'").fetch_all(&s.db).await?{let mut ids:Vec<String>=serde_json::from_str(&row.get::<String,_>("value"))?;for id in &mut ids {if let Some(new)=aliases.get(id){*id=new.clone();}}ids.sort();ids.dedup();referenced.extend(ids.iter().cloned());sqlx::query("UPDATE metadata_overrides SET value=$1 WHERE logical_key=$2 AND field='categoryIds' AND value=$3").bind(serde_json::to_string(&ids)?).bind(row.get::<String,_>("logical_key")).bind(row.get::<String,_>("value")).execute(&s.db).await?;}
 let mut removed=0;for (old,new) in aliases{sqlx::query("UPDATE categories SET parent_id=$1 WHERE parent_id=$2").bind(new).bind(&old).execute(&s.db).await?;removed+=sqlx::query("DELETE FROM categories WHERE id=$1").bind(old).execute(&s.db).await?.rows_affected() as usize;}
 for _ in 0..3{for row in &rows{let id:String=row.get("id");if !referenced.contains(&id){removed+=sqlx::query("DELETE FROM categories WHERE id=$1 AND NOT EXISTS(SELECT 1 FROM categories c WHERE c.parent_id=$1)").bind(id).execute(&s.db).await?.rows_affected() as usize;}}}
 for asset in touched {crate::metadata::sync_asset(s,&asset).await?;}
 Ok(removed)
}

pub fn start(s:AppState){tokio::spawn(async move{
 if s.sources.catalog.library.get_value("taxonomy_cleanup_v1").ok().flatten().as_deref()!=Some("1") {
  let owner=uuid::Uuid::new_v4().to_string();let now=crate::routes::now();
  let claim=sqlx::query("INSERT INTO source_job_leases(job_id,owner,expires_at) VALUES('taxonomy-cleanup',$1,$2) ON CONFLICT(job_id) DO UPDATE SET owner=excluded.owner,expires_at=excluded.expires_at WHERE source_job_leases.expires_at<$3").bind(&owner).bind(now+3600000).bind(now).execute(&s.db).await;
  if claim.is_ok_and(|c|c.rows_affected()>0) {match cleanup(&s).await{Ok(_)=>{let _=s.sources.catalog.library.set_value("taxonomy_cleanup_v1","1");},Err(e)=>tracing::warn!(error=%e,"Taxonomy cleanup deferred")};let _=sqlx::query("DELETE FROM source_job_leases WHERE job_id='taxonomy-cleanup' AND owner=$1").bind(owner).execute(&s.db).await;}
 }
 let mut watch=crate::sources::CatalogWatch::default();
 loop{if let Err(e)=work_when_changed(&s,&mut watch).await{tracing::warn!(error=%e,"Taxonomy deferred");}tokio::time::sleep(std::time::Duration::from_secs(5)).await;}});}
pub async fn categories(s:&AppState,only_used:bool)->anyhow::Result<Value>{
 let rows=sqlx::query("SELECT id,parent_id,name FROM categories ORDER BY name,id").fetch_all(&s.db).await?;
 let mut counts=std::collections::HashMap::<String,u64>::new();let parents=rows.iter().map(|r|(r.get::<String,_>("id"),r.get::<Option<String>,_>("parent_id"))).collect::<std::collections::HashMap<_,_>>();
 for r in sqlx::query("SELECT e.payload FROM asset_metadata_effective e JOIN asset_registry a ON a.id=e.asset_id JOIN packs p ON p.id=a.pack_id LEFT JOIN samples s ON s.id=a.id LEFT JOIN presets pr ON pr.id=a.id WHERE p.status='published' AND (s.status='published' OR pr.status='published')").fetch_all(&s.db).await?{let v:Value=serde_json::from_str(&r.get::<String,_>("payload"))?;let mut used=std::collections::HashSet::new();for id in v["categoryIds"].as_array().into_iter().flatten().filter_map(Value::as_str){let mut next=Some(id.to_owned());for _ in 0..16{let Some(id)=next else{break};if !used.insert(id.clone()){break;}next=parents.get(&id).cloned().flatten();}}for id in used{*counts.entry(id).or_default()+=1;}}
 Ok(json!({"categories":rows.iter().filter(|r|!only_used||counts.get(&r.get::<String,_>("id")).copied().unwrap_or(0)>0).map(|r|json!({"id":r.get::<String,_>("id"),"name":r.get::<String,_>("name"),"parentId":r.get::<Option<String>,_>("parent_id"),"count":counts.get(&r.get::<String,_>("id")).copied().unwrap_or(0)})).collect::<Vec<_>>()}))
}
