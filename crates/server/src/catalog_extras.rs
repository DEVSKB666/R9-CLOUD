//! MIDI and plugin presets share the pack tree while keeping source formats opaque.
use crate::{auth::User, error::{ApiError, ApiResult}, AppState};
use anyhow::{ensure, Context, Result};
use axum::{body::Body, extract::{Path, Query, State}, http::{header, Response, StatusCode}, Json};
use r9_cloud_library::{archive::ArchiveEntry, cloud::{content_version, DriveFile, WatchRoot}};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{any::AnyRow, Row};
use std::{collections::HashMap, io::{Read, Seek, SeekFrom}, path::Path as FilePath, time::Duration};

const PREVIEW_LIMIT: u64 = 2 * 1024 * 1024;
const ORIGINAL_LIMIT: u64 = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Origin {
    file: DriveFile,
    member: Option<ArchiveEntry>,
}

fn extension(name: &str) -> String {
    FilePath::new(name).extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn classify(path: &str) -> Option<(&'static str, &'static str)> {
    if r9_cloud_library::archive::ignored_member(path) { return None; }
    match extension(path).as_str() {
        "mid" | "midi" => Some(("midi", "")),
        "fst" => Some(("preset", "fl-studio")),
        "serumpreset" => Some(("preset", "serum")),
        "fxp" | "fxb" | "vstpreset" => {
            let context = path.to_ascii_lowercase();
            let words = context.split(|ch: char| !ch.is_ascii_alphanumeric());
            let mut plugin = "other";
            for word in words {
                if matches!(word, "serum" | "serum2") { plugin = "serum"; break; }
                if matches!(word, "sylenth" | "sylenth1") { plugin = "sylenth1"; break; }
            }
            Some(("preset", plugin))
        }
        _ => None,
    }
}

pub(crate) fn direct(name: &str) -> bool {
    extension(name) != "fst" && classify(name).is_some()
}

pub(crate) async fn discover(s: &AppState, root: &WatchRoot, file: &DriveFile) -> Result<()> {
    discover_among(s, root, file, &mut HashMap::new()).await
}

/// One of several files taken in together. The pack a folder's files belong to is
/// read from all the folder's sounds, so `homes` keeps it for the folder's other files.
pub(crate) async fn discover_among(s: &AppState, root: &WatchRoot, file: &DriveFile, homes: &mut HashMap<String, Option<String>>) -> Result<()> {
    if !crate::production::enabled(s) || !direct(&file.name) || file.trashed ||
        crate::management::excluded(s,&root.id,&file.id).await? { return Ok(()); }
    let Some(context) = file.parents.iter().find_map(|parent| s.sources.catalog.context(root,parent).ok().flatten()) else {
        return Ok(());
    };
    let folder = context.path.strip_prefix(&format!("{}/",root.name))
        .and_then(|path| path.split_once('/').map(|(_,sub)| sub)).unwrap_or("");
    let path = format!("{}/{}",context.path,file.name);
    let (kind, plugin) = classify(&path).context("Invalid asset type")?;
    let home = match homes.get(&context.pack_id) {
        Some(home) => home.clone(),
        None => {
            let home = crate::pack_registry::folder_home(s, &context.pack_id).await?;
            homes.insert(context.pack_id.clone(), home.clone());
            home
        }
    };
    save(s, root, file, None, home, &context.pack_id, &context.pack, &file.name, folder, kind, plugin).await
}

pub(crate) async fn discover_zip(s: &AppState, root: &WatchRoot, file: &DriveFile, entries: &[ArchiveEntry]) -> Result<()> {
    if !crate::production::enabled(s) || crate::management::excluded(s,&root.id,&file.id).await? { return Ok(()); }
    let title = FilePath::new(&file.name).file_stem().and_then(|v|v.to_str()).unwrap_or(&file.name);
    let layout = r9_cloud_library::pack_layout::Layout::detect(title, entries.iter().map(|e| e.path.as_str()));
    let logical_title = layout.pack_title(title, entries.first().map(|e|e.path.as_str()).unwrap_or(""));
    let series = r9_cloud_library::pack_layout::Layout::canonical(&logical_title);
    let archive_identity = format!("drive:{}:{}",root.id,crate::drive_extract::pack_node_id(&root.id,&file.id,""));
    let containing_pack = crate::pack_registry::archive_parent(&s.sources.catalog, root, file, &layout)?;
    for entry in entries {
        let Some((kind, plugin)) = classify(&entry.path) else { continue; };
        let group = layout.group(&entry.path).context("Archive asset pack is missing")?;
        let normalized = layout.normalized_path(&entry.path);
        let (folder,filename) = normalized.rsplit_once('/').unwrap_or(("",normalized));
        let (identity,name,folder) = if let Some(parent) = &containing_pack {
            (parent.identity.clone(), parent.title.as_str(), parent.member_folder(normalized))
        } else if layout.folders.len() > 1 {
            (format!("{archive_identity}:{}",group.folder), group.name.as_str(), folder.to_owned())
        } else {
            (format!("pack-v4:{}",series.key),series.name.as_str(), folder.to_owned())
        };
        save(s, root, file, Some(entry), None, &identity, name, filename, &folder, kind, plugin).await?;
    }
    let version = content_version(file);
    sqlx::query("UPDATE catalog_extras SET status='removed' WHERE root_id=$1 AND file_id=$2 AND version<>$3 AND status='published'")
        .bind(&root.id).bind(&file.id).bind(version).execute(&s.db).await?;
    Ok(())
}

async fn pack_alias(s: &AppState, mut id: String) -> Result<String> {
    for _ in 0..16 {
        let next: Option<String> = sqlx::query_scalar("SELECT target_id FROM canonical_pack_aliases WHERE alias_id=$1")
            .bind(&id).fetch_optional(&s.db).await?;
        match next { Some(next) => id = next, None => return Ok(id) }
    }
    anyhow::bail!("Pack alias cycle");
}

#[allow(clippy::too_many_arguments)]
async fn save(s:&AppState,root:&WatchRoot,file:&DriveFile,member:Option<&ArchiveEntry>,home:Option<String>,identity:&str,pack_title:&str,
    filename:&str,folder:&str,kind:&str,plugin:&str) -> Result<()> {
    let size = member.map(|m|m.bytes).unwrap_or_else(||file.size.parse().unwrap_or(0));
    if size == 0 || size > i64::MAX as u64 { return Ok(()); }
    // The same pack as the upload's sounds: see pack_registry::arriving_pack.
    let own = hex::encode(Sha256::digest(identity.as_bytes()));
    let existing = crate::pack_registry::pack_titles(s, [own, crate::pack_registry::identity(pack_title).0]).await?;
    let pack = pack_alias(s, home.unwrap_or_else(|| crate::pack_registry::arriving_pack(pack_title, identity, member.is_some(), &existing))).await?;
    let path = member.map_or("", |m|m.path.as_str());
    let id = hex::encode(Sha256::digest(format!("catalog-extra:{}:{}:{path}",root.id,file.id)));
    let version = content_version(file);
    let manifest = serde_json::to_string(&Origin {file:file.clone(),member:member.cloned()})?;
    let mut tx = s.db.begin().await?;
    let deleted:i64 = sqlx::query_scalar("SELECT count(*) FROM pack_lifecycle WHERE pack_id=$1 AND state='deleted'")
        .bind(&pack).fetch_one(&mut *tx).await?;
    if deleted > 0 { return Ok(()); }
    sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES($1,$2,'published',$3) ON CONFLICT(id) DO NOTHING")
        .bind(&pack).bind(pack_title).bind(crate::routes::now()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO catalog_extras(id,root_id,file_id,version,entry_path,pack_id,kind,plugin,filename,folder_path,search_text,byte_size,manifest,preview_state,created_at)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
        ON CONFLICT(id) DO UPDATE SET version=excluded.version,pack_id=excluded.pack_id,plugin=excluded.plugin,
        filename=excluded.filename,folder_path=excluded.folder_path,search_text=excluded.search_text,byte_size=excluded.byte_size,manifest=excluded.manifest,
        status='published',preview=CASE WHEN catalog_extras.version=excluded.version THEN catalog_extras.preview ELSE NULL END,
        preview_state=CASE WHEN catalog_extras.version=excluded.version THEN catalog_extras.preview_state ELSE excluded.preview_state END,
        attempts=CASE WHEN catalog_extras.version=excluded.version THEN catalog_extras.attempts ELSE 0 END,
        next_attempt=CASE WHEN catalog_extras.version=excluded.version THEN catalog_extras.next_attempt ELSE 0 END
        WHERE catalog_extras.version<>excluded.version OR catalog_extras.pack_id<>excluded.pack_id
        OR catalog_extras.folder_path<>excluded.folder_path OR catalog_extras.filename<>excluded.filename OR catalog_extras.status<>'published'")
        .bind(id).bind(&root.id).bind(&file.id).bind(version).bind(path).bind(pack).bind(kind).bind(plugin)
        .bind(filename).bind(folder).bind(format!("{filename} {folder} {pack_title} {plugin}").to_lowercase())
        .bind(size as i64).bind(manifest).bind(if size<=PREVIEW_LIMIT {"pending"} else {"unsupported"})
        .bind(crate::routes::now()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn reconcile(s:&AppState,root:&str,ids:&[String]) -> Result<()> {
    if !crate::production::enabled(s) { return Ok(()); }
    let missing = {
        let db=s.sources.catalog.library.connect()?;
        let mut active=db.prepare("SELECT EXISTS(SELECT 1 FROM drive_nodes n JOIN drive_watches w ON w.id=n.root_id WHERE n.root_id=?1 AND n.file_id=?2 AND n.removed=0 AND w.enabled=1 AND w.removed=0)")?;
        let mut missing=Vec::new();
        for id in ids {
            if !active.query_row(rusqlite::params![root,id],|r|r.get::<_,bool>(0))? { missing.push(id); }
        }
        missing
    };
    for batch in missing.chunks(128) {
        let placeholders=crate::sources::file_parameters(2,batch.len());
        let sql=format!("UPDATE catalog_extras SET status='removed' WHERE root_id=$1 AND file_id IN ({placeholders}) AND status='published'");
        let mut query=sqlx::query(&sql).bind(root);
        for id in batch { query=query.bind(*id); }
        query.execute(&s.db).await?;
    }
    Ok(())
}

pub(crate) async fn reconcile_root(s:&AppState,root:&str) -> Result<()> {
    if !crate::production::enabled(s) { return Ok(()); }
    let ids:Vec<String>=sqlx::query_scalar("SELECT DISTINCT file_id FROM catalog_extras WHERE root_id=$1 AND status='published'")
        .bind(root).fetch_all(&s.db).await?;
    reconcile(s,root,&ids).await
}

pub(crate) async fn active(s:&AppState, id:&str) -> ApiResult<()> {
    let active:Option<i64>=sqlx::query_scalar("SELECT CAST(1 AS BIGINT) FROM users WHERE id=$1 AND status='active'")
        .bind(id).fetch_optional(&s.db).await?;
    if active.is_some() { Ok(()) } else { Err(ApiError::forbidden()) }
}

#[derive(Deserialize)]
#[serde(default,rename_all="camelCase")]
pub struct CatalogQuery {
    kind:String, q:String, pack_id:String, folder:String, plugin:String, cursor:String,
}
impl Default for CatalogQuery {
    fn default()->Self {
        Self{kind:"sample".into(),q:String::new(),pack_id:String::new(),folder:String::new(),plugin:String::new(),cursor:String::new()}
    }
}
const EFFECTIVE_PLUGIN:&str = "COALESCE(NULLIF(a.plugin_override,''),a.plugin)";
/// Names and folders of published files, open to guests. The content ([`detail`],
/// [`original`]) needs an account.
pub async fn list(State(s):State<AppState>,_:crate::full_stream::Guest,Query(q):Query<CatalogQuery>) -> ApiResult<Json<Value>> {
    if !crate::production::enabled(&s) { return Err(ApiError::not_found()); }
    if !matches!(q.kind.as_str(),"sample"|"midi"|"preset") || q.q.len()>300 || q.folder.len()>1024 {
        return Err(ApiError::bad("Invalid catalog filter"));
    }
    let (time,id)=if q.cursor.is_empty() {(i64::MAX,"~")} else {
        let (time,id)=q.cursor.split_once(':').ok_or_else(||ApiError::bad("Invalid catalog cursor"))?;
        if !r9_cloud_library::cloud::valid_sha(id) && uuid::Uuid::parse_str(id).is_err() {
            return Err(ApiError::bad("Invalid catalog cursor"));
        }
        (time.parse::<i64>().map_err(|_|ApiError::bad("Invalid catalog cursor"))?,id)
    };
    let term=format!("%{}%", q.q.trim().to_lowercase().replace('!',"!!").replace('%',"!%").replace('_',"!_"));
    let json_folder=if s.config.database_url.starts_with("sqlite:") {
        "COALESCE(json_extract(m.payload,'$.folderPath'),'')"
    } else {"COALESCE(CAST(m.payload AS JSONB)->>'folderPath','')"};
    // Filter on each source before merging, so either branch can use its cursor index.
    let common="($2='' OR a.pack_id=$2) AND (a.created_at<$3 OR (a.created_at=$3 AND a.id<$4)) AND p.status='published'";
    let thumbnail=if s.config.database_url.starts_with("sqlite:") {
        "COALESCE(json_extract(a.preview,'$.thumbnail'),'[]')"
    } else { "COALESCE(CAST(CAST(a.preview AS JSONB)->'thumbnail' AS TEXT),'[]')" };
    let sample=format!("SELECT a.id,a.pack_id,a.filename,a.name,p.title AS pack,a.bytes AS byte_size,
        '' AS plugin,{json_folder} AS folder_path,'sample' AS kind,'sample' AS delivery,'ready' AS preview_state,
        a.created_at,'' AS version,'[]' AS thumbnail FROM samples a JOIN packs p ON p.id=a.pack_id LEFT JOIN asset_metadata_effective m ON m.asset_id=a.id
        WHERE a.status='published' AND {common} AND ($6='' OR {json_folder}=$6)
        AND (LOWER(a.filename || ' ' || a.name) LIKE $1 ESCAPE '!' OR LOWER(p.title) LIKE $1 ESCAPE '!')");
    let extras=format!("SELECT a.id,a.pack_id,a.filename,a.filename AS name,p.title AS pack,a.byte_size,
        {EFFECTIVE_PLUGIN} AS plugin,a.folder_path,a.kind,'extra' AS delivery,a.preview_state,a.created_at,a.version,{thumbnail} AS thumbnail
        FROM catalog_extras a JOIN packs p ON p.id=a.pack_id
        WHERE a.status='published' AND {common} AND a.kind=$5 AND ($6='' OR a.folder_path=$6)
        AND ($7='' OR {EFFECTIVE_PLUGIN}=$7) AND (a.search_text LIKE $1 ESCAPE '!' OR LOWER(p.title) LIKE $1 ESCAPE '!')")
;
    let fst=format!("SELECT a.id,a.pack_id,a.filename,a.name,p.title AS pack,a.bytes AS byte_size,
        'fl-studio' AS plugin,{json_folder} AS folder_path,'preset' AS kind,'preset' AS delivery,
        'ready' AS preview_state,a.created_at,a.version,'[]' AS thumbnail FROM presets a JOIN packs p ON p.id=a.pack_id
        LEFT JOIN asset_metadata_effective m ON m.asset_id=a.id WHERE a.status='published' AND {common} AND $5='preset'
        AND ($6='' OR {json_folder}=$6) AND ($7='' OR $7='fl-studio') AND
        (LOWER(a.filename || ' ' || a.name) LIKE $1 ESCAPE '!' OR LOWER(p.title) LIKE $1 ESCAPE '!')");
    let sql = match q.kind.as_str() {
        "sample"=>format!("{sample} ORDER BY a.created_at DESC,a.id DESC LIMIT 51"),
        "midi"=>format!("{extras} ORDER BY a.created_at DESC,a.id DESC LIMIT 51"),
        _=>format!("SELECT * FROM ({extras} UNION ALL {fst}) AS assets ORDER BY assets.created_at DESC,assets.id DESC LIMIT 51"),
    };
    let sql = if q.kind=="sample" { sql.replace("$6","$5") } else { sql };
    let mut query=sqlx::query(&sql).bind(term).bind(q.pack_id).bind(time).bind(id);
    if q.kind=="sample" { query=query.bind(q.folder); }
    else { query=query.bind(q.kind).bind(q.folder).bind(q.plugin); }
    let rows=query.fetch_all(&s.db).await?;
    let next=if rows.len()>50 {rows.get(49).map(|r|format!("{}:{}",r.get::<i64,_>("created_at"),r.get::<String,_>("id")))}else{None};
    Ok(Json(json!({"items":rows.iter().take(50).map(item).collect::<Vec<_>>(),"nextCursor":next})))
}

fn item(r:&AnyRow)->Value {
    json!({"id":r.get::<String,_>("id"),"packId":r.get::<String,_>("pack_id"),"pack":r.get::<String,_>("pack"),
    "name":r.get::<String,_>("name"),"filename":r.get::<String,_>("filename"),"bytes":r.get::<i64,_>("byte_size"),
    "folderPath":r.get::<String,_>("folder_path"),"kind":r.get::<String,_>("kind"),"plugin":r.get::<String,_>("plugin"),
    "delivery":r.get::<String,_>("delivery"),"previewState":r.get::<String,_>("preview_state"),"version":r.get::<String,_>("version"),
    "thumbnail":serde_json::from_str::<Value>(&r.get::<String,_>("thumbnail")).unwrap_or(json!([]))})
}

async fn origin(s:&AppState,row:&AnyRow,limit:u64)->Result<Vec<u8>> {
    let origin:Origin=serde_json::from_str(&row.get::<String,_>("manifest"))?;
    let size=row.get::<i64,_>("byte_size") as u64;
    ensure!(size>0 && size<=limit,"Asset exceeds the delivery limit");
    let root:String=row.get("root_id");
    let (watch,current,_)=s.sources.catalog.resource(&origin.file.id)?;
    ensure!(watch.enabled && watch.id==root && content_version(&current)==row.get::<String,_>("version"),"Asset source changed");
    let file_size=current.size.parse::<u64>()?;
    let source=if let Some(_) = origin.member {
        crate::remote_audio::RemoteAudio::archive(s,&current)?.for_waveform(limit==PREVIEW_LIMIT)
    } else {
        crate::remote_audio::RemoteAudio::header(s,&current,s.sources.token(s).await?)?.for_waveform(limit==PREVIEW_LIMIT)
    };
    let member=origin.member;
    let bytes=tokio::task::spawn_blocking(move||->Result<Vec<u8>>{
        let mut source=source;
        let mut bytes=Vec::with_capacity(size as usize);
        if let Some(member)=member {
            let start=r9_cloud_library::archive::data_start(&mut source,&member,file_size)?;
            source.seek(SeekFrom::Start(start))?;
            let compressed=source.take(member.compressed);
            match member.method {
                0=>{compressed.take(size+1).read_to_end(&mut bytes)?;}
                8=>{flate2::read::DeflateDecoder::new(compressed).take(size+1).read_to_end(&mut bytes)?;}
                _=>anyhow::bail!("Unsupported ZIP member"),
            }
            ensure!(crc32fast::hash(&bytes)==member.crc,"Archive checksum failed");
        } else {
            source.take(size+1).read_to_end(&mut bytes)?;
        }
        ensure!(bytes.len() as u64==size,"Asset size changed");
        Ok(bytes)
    }).await??;
    if origin.file.sha256_checksum.len()==64 && origin.file.size.parse::<u64>()? == size {
        ensure!(hex::encode(Sha256::digest(&bytes))==origin.file.sha256_checksum,"Asset checksum failed");
    } else {
        s.sources.verify_file_version(s,&current).await?;
    }
    Ok(bytes)
}

async fn published(s:&AppState,id:&str)->ApiResult<AnyRow> {
    if !crate::production::enabled(s) || !r9_cloud_library::cloud::valid_sha(id) { return Err(ApiError::not_found()); }
    sqlx::query("SELECT e.* FROM catalog_extras e JOIN packs p ON p.id=e.pack_id WHERE e.id=$1 AND e.status='published' AND p.status='published'")
        .bind(id).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)
}

pub async fn detail(State(s):State<AppState>,User(user):User,Path(id):Path<String>)->ApiResult<Json<Value>> {
    active(&s,&user.sub).await?;
    let row=match published(&s,&id).await {
        Ok(row)=>row,
        Err(error) if error.0==StatusCode::NOT_FOUND && crate::production::enabled(&s) => {
            let preset=legacy_preset(&s,&id).await?;
            return Ok(Json(json!({"version":preset.get::<String,_>("version"),"previewState":"ready","preview":crate::presets::preset_json(&preset)?})));
        }
        Err(error)=>return Err(error),
    };
    if row.get::<String,_>("preview_state")=="pending" {
        sqlx::query("UPDATE catalog_extras SET next_attempt=$1 WHERE id=$2 AND preview_state='pending' AND next_attempt=0")
            .bind(-crate::routes::now()).bind(&id).execute(&s.db).await?;
    }
    let preview = row.try_get::<Option<String>,_>("preview")?.and_then(|v|serde_json::from_str::<Value>(&v).ok());
    Ok(Json(json!({"version":row.get::<String,_>("version"),"previewState":row.get::<String,_>("preview_state"),"preview":preview})))
}

pub async fn override_plugin(State(s):State<AppState>,_: crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,Path(id):Path<String>,Json(body):Json<Value>)->ApiResult<Json<Value>> {
    let row=published(&s,&id).await?;
    let plugin=body["plugin"].as_str().unwrap_or("");
    if row.get::<String,_>("kind")!="preset" || !matches!(plugin,""|"serum"|"sylenth1"|"other"|"fl-studio") {
        return Err(ApiError::bad("Invalid preset type"));
    }
    sqlx::query("UPDATE catalog_extras SET plugin_override=$1 WHERE id=$2").bind(plugin).bind(id).execute(&s.db).await?;
    Ok(Json(json!({"ok":true})))
}

async fn legacy_preset(s:&AppState,id:&str)->ApiResult<AnyRow> {
    if !r9_cloud_library::cloud::valid_sha(id) {return Err(ApiError::not_found())}
    sqlx::query("SELECT a.*,p.title AS pack_name FROM presets a JOIN packs p ON p.id=a.pack_id
        WHERE a.id=$1 AND a.status='published' AND p.status='published'").bind(id)
        .fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)
}

#[derive(Deserialize)]
pub struct OriginalQuery { version:Option<String> }

pub async fn original(State(s):State<AppState>,User(user):User,Path(id):Path<String>,Query(input):Query<OriginalQuery>)->ApiResult<Response<Body>> {
    if !crate::production::enabled(&s) {return Err(ApiError::not_found())}
    crate::admin_modules::require_cloud_available(&s).await?;
    active(&s,&user.sub).await?;
    static SLOTS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(2);
    let permit=SLOTS.try_acquire().map_err(|_|ApiError(StatusCode::TOO_MANY_REQUESTS,"BUSY","Two file transfers are active".into()))?;
    let check=|row:&AnyRow|->ApiResult<String> {
        let version=row.get::<String,_>("version");
        if input.version.as_ref().is_some_and(|wanted|wanted!=&version) {return Err(ApiError::conflict("Asset changed; refresh the catalog"))}
        Ok(version)
    };
    let (bytes,filename,version)=match published(&s,&id).await {
        Ok(row)=>{
            let version=check(&row)?;
            (origin(&s,&row,ORIGINAL_LIMIT).await?,row.get::<String,_>("filename"),version)
        }
        Err(error) if error.0==StatusCode::NOT_FOUND=>{
            let row=legacy_preset(&s,&id).await?;
            let version=check(&row)?;
            if row.get::<i64,_>("bytes")>ORIGINAL_LIMIT as i64 {return Err(ApiError::bad("Original exceeds the delivery limit"))}
            let (path,hash,size)=crate::presets::selected_file(&s,&id).await?;
            let lease=s.sources.lease(&path);
            let bytes=tokio::fs::read(path).await.map_err(anyhow::Error::from)?;
            if bytes.len() as u64!=size || hex::encode(Sha256::digest(&bytes))!=hash { return Err(ApiError::conflict("Preset changed during delivery")); }
            drop(lease);
            (bytes,row.get::<String,_>("filename"),version)
        }
        Err(error)=>return Err(error),
    };
    let hash=hex::encode(Sha256::digest(&bytes));
    let size=bytes.len();
    let stream=async_stream::stream! { let _permit=permit; yield Ok::<_,std::io::Error>(axum::body::Bytes::from(bytes)); };
    Response::builder().header(header::CONTENT_TYPE,"application/octet-stream").header(header::CONTENT_LENGTH,size)
        .header(header::CACHE_CONTROL,"private, no-store").header("x-r9-sha256",hash.clone()).header("x-samplevault-sha256",hash)
        .header("x-r9-filename",hex::encode(filename.as_bytes())).header("x-samplevault-filename",hex::encode(filename.as_bytes()))
        .header("x-r9-version",hex::encode(version.as_bytes())).header("x-samplevault-version",hex::encode(version.as_bytes()))
        .body(Body::from_stream(stream)).map_err(|e|anyhow::Error::from(e).into())
}

async fn preview(s:&AppState)->Result<bool> {
    let row=sqlx::query("SELECT e.* FROM catalog_extras e JOIN packs p ON p.id=e.pack_id WHERE e.preview_state='pending' AND e.next_attempt<=$1 AND e.status='published' AND p.status='published' ORDER BY e.next_attempt,e.id LIMIT 1")
        .bind(crate::routes::now()).fetch_optional(&s.db).await?;
    let Some(row)=row else{return Ok(false)};
    let id:String=row.get("id");
    let version:String=row.get("version");
    let result=async {
        let bytes=origin(s,&row,PREVIEW_LIMIT).await?;
        if row.get::<String,_>("kind")=="midi" {
            let midi=crate::midi::parse(&bytes)?;
            let stride=midi.notes.len().div_ceil(48).max(1);
            let thumbnail=midi.notes.iter().step_by(stride).take(48)
                .map(|note|(note.start as f64/midi.ticks.max(1) as f64,note.pitch)).collect::<Vec<_>>();
            let mut value=serde_json::to_value(midi)?;
            value["thumbnail"]=json!(thumbnail);
            Ok::<_,anyhow::Error>(value)
        } else {
            let filename:String=row.get("filename");
            let value=match extension(&filename).as_str(){
                "fst"=>serde_json::to_value(r9_cloud_library::preset::inspect(&mut std::io::Cursor::new(&bytes),bytes.len() as u64)?)?,
                "fxp"|"fxb" if bytes.starts_with(b"CcnK") && bytes.len()>=20=>{
                    let id=String::from_utf8_lossy(&bytes[16..20]);
                    json!({"format":extension(&filename),"pluginId":id,"formatVersion":u32::from_be_bytes(bytes[12..16].try_into()?)})
                }
                _=>json!({"format":extension(&filename)}),
            };
            Ok(value)
        }
    }.await;
    match result {
        Ok(data)=>{sqlx::query("UPDATE catalog_extras SET preview=$1,preview_state='ready' WHERE id=$2 AND version=$3")
            .bind(data.to_string()).bind(id).bind(version).execute(&s.db).await?;}
        Err(_)=>{
            let attempts=row.get::<i64,_>("attempts")+1;
            sqlx::query("UPDATE catalog_extras SET attempts=$1,preview_state=$2,next_attempt=$3 WHERE id=$4 AND version=$5")
                .bind(attempts).bind(if attempts>=3 {"unavailable"} else {"pending"}).bind(crate::routes::now()+30_000*attempts)
                .bind(id).bind(version).execute(&s.db).await?;
        }
    }
    Ok(true)
}

pub async fn run(s: AppState)->Result<()> {
    let mut cursor=0i64;
    let mut seed=true;
    loop {
        if !crate::connections::connected(&s.config) || crate::connections::rejected(&s.config)? {
            tokio::time::sleep(Duration::from_secs(5)).await;continue;
        }
        if seed {
            let page={
                let db=s.sources.catalog.library.connect()?;
                let mut q=db.prepare("SELECT n.rowid,n.root_id,n.payload FROM drive_nodes n JOIN drive_watches w ON w.id=n.root_id
                    WHERE n.rowid>?1 AND n.removed=0 AND w.enabled=1 AND w.removed=0 ORDER BY n.rowid LIMIT 256")?;
                let rows=q.query_map([cursor],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            seed = !page.is_empty();
            let roots=s.sources.catalog.roots()?;
            let mut homes=HashMap::new();
            for (next,id,payload) in page {
                cursor=next;
                let file:DriveFile=serde_json::from_str(&payload)?;
                let Some(root)=roots.iter().find(|r|r.id==id && r.enabled) else {continue};
                if direct(&file.name) {discover_among(&s,root,&file,&mut homes).await?;}
                if file.zip() && crate::drive_extract::zip_mode(&s,root).await?!="off" {
                    let key=format!("catalog-extra-zip:{}:{}:{}",root.id,file.id,content_version(&file));
                    if s.sources.catalog.library.get_value(&key)?.is_none() {
                        let result=async {
                            let size=file.size.parse::<u64>()?;
                            let archive=crate::remote_audio::RemoteAudio::archive(&s,&file)?.for_index(&s,&file);
                            let entries=tokio::task::spawn_blocking(move||r9_cloud_library::archive::directory(archive,size,200*1024*1024*1024)).await??;
                            discover_zip(&s,root,&file,&entries).await?;
                            s.sources.catalog.library.set_value(&key,"complete")
                        }.await;
                        if result.is_err() { tracing::warn!("Extra archive index deferred until next worker start or Drive change"); }
                    }
                }
            }
        }
        if !preview(&s).await? {
            tokio::time::sleep(Duration::from_millis(if seed {40}else{600})).await;
        }
    }
}
