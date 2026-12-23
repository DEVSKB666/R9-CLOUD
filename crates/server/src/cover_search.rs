//! Optional Google Images via Serper. Local Drive artwork always wins.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::{ensure, Context, Result};
use axum::{extract::State, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::sync::Arc;
fn key_path(s: &AppState) -> std::path::PathBuf {
    s.config.cloud_data_dir.join("serper-key.sealed")
}
pub(crate) async fn key(s: &AppState) -> Result<Option<String>> {
    if let Ok(v) = std::env::var("SERPER_API_KEY") {
        if !v.trim().is_empty() {
            return Ok(Some(v));
        }
    }
    match tokio::fs::read_to_string(key_path(s)).await {
        Ok(v) => Ok(Some(crate::connections::unseal(&s.config, &v)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
/// Seal a credential and write it atomically with private permissions.
pub(crate) async fn write_sealed(s: &AppState, path: &std::path::Path, secret: &str) -> Result<()> {
    tokio::fs::create_dir_all(&s.config.cloud_data_dir).await?;
    let sealed = crate::connections::seal(&s.config, secret)?;
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        options.mode(0o600);
    }
    use tokio::io::AsyncWriteExt;
    let mut file = options.open(&temp).await?;
    file.write_all(sealed.as_bytes()).await?;
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&temp, path).await?;
    Ok(())
}
pub async fn status(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT state,COUNT(*) AS n FROM pack_web_covers GROUP BY state")
        .fetch_all(&s.db)
        .await?;
    let states = rows
        .iter()
        .map(|r| (r.get::<String, _>("state"), json!(r.get::<i64, _>("n"))))
        .collect::<serde_json::Map<_, _>>();
    let packs=sqlx::query("SELECT p.id,p.title,COALESCE(w.state,'missing') AS state,COALESCE(w.error,'') AS error,COALESCE((SELECT l.cover_asset_id FROM asset_cover_links l JOIN asset_registry a ON a.id=l.asset_id WHERE a.pack_id=p.id AND l.cover_asset_id!='' ORDER BY l.cover_asset_id LIMIT 1),'') AS cover,COALESCE(w.source_url,'') AS source FROM packs p LEFT JOIN pack_web_covers w ON w.pack_id=p.id WHERE p.status='published' AND EXISTS(SELECT 1 FROM samples WHERE pack_id=p.id AND status='published') ORDER BY p.title").fetch_all(&s.db).await?;
    let packs=packs.iter().map(|r|json!({"id":r.get::<String,_>("id"),"title":r.get::<String,_>("title"),"state":r.get::<String,_>("state"),"error":r.get::<String,_>("error"),"coverAssetId":r.get::<String,_>("cover"),"source":r.get::<String,_>("source")})).collect::<Vec<_>>();
    Ok(Json(
        json!({"provider":"Serper / Google Images","configured":key(&s).await?.is_some(),"dailyLimit":25,"states":states,"packs":packs}),
    ))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    api_key: String,
}
pub async fn configure(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SettingsWrite>,
    Json(input): Json<Settings>,
) -> ApiResult<Json<Value>> {
    if input.api_key.len() < 16
        || input.api_key.len() > 512
        || input.api_key.chars().any(char::is_control)
    {
        return Err(ApiError::bad("Enter a valid Serper API key"));
    }
    write_sealed(&s, &key_path(&s), input.api_key.trim()).await?;
    // A new key: search again now, including packs a refused key held back.
    KEY_REFUSED_UNTIL.store(0, std::sync::atomic::Ordering::Relaxed);
    sqlx::query("UPDATE pack_web_covers SET next_attempt=0 WHERE state='failed'")
        .execute(&s.db)
        .await?;
    let mut tx = s.db.begin().await?;
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "cover.search.configured",
        "serper",
        json!(null),
        json!({"configured":true}),
        "Owner enabled Google Images cover search",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"configured":true})))
}
pub async fn fallback(s: &AppState, asset: &str) -> Result<Option<String>> {
    Ok(sqlx::query("SELECT w.cover_asset_id FROM pack_web_covers w JOIN asset_registry a ON a.pack_id=w.pack_id WHERE a.id=$1 AND w.state IN ('verified','archive','drive') AND w.cover_asset_id!=''").bind(asset).fetch_optional(&s.db).await?.map(|r|r.get("cover_asset_id")))
}
fn relevant(title: &str, candidate: &str) -> bool {
    let words = r9_cloud_library::taxonomy::words(title);
    let terms = words
        .split_whitespace()
        .filter(|w| !matches!(*w, "sample" | "samples" | "pack" | "wav" | "zip" | "rar"))
        .collect::<Vec<_>>();
    let found = r9_cloud_library::taxonomy::words(candidate);
    !terms.is_empty()
        && terms
            .iter()
            .filter(|w| found.contains(&format!(" {w} ")))
            .count()
            * 5
            >= terms.len() * 4
}
/// A pack fallback only fills gaps. Each batch publishes artwork, effective
/// metadata and catalog events together without rewriting analysis or audio.
pub(crate) async fn publish_missing(s: &AppState, pack: &str, cover: &str) -> Result<u64> {
    let mut count = 0;
    loop {
        let mut tx = s.db.begin().await?;
        let ids = sqlx::query_scalar::<_, String>("UPDATE samples SET cover_asset_id=$1
            WHERE id IN (SELECT s.id FROM samples s JOIN asset_registry a ON a.id=s.id
            WHERE s.pack_id=$2 AND s.status='published' AND COALESCE(s.cover_asset_id,'')=''
            ORDER BY s.id LIMIT 128) AND COALESCE(cover_asset_id,'')='' RETURNING id")
            .bind(cover).bind(pack).fetch_all(&mut *tx).await?;
        if ids.is_empty() { break; }
        let bindings = crate::sources::file_parameters(2, ids.len());
        let replacement = if s.config.database_url.starts_with("sqlite:") {
            "json_set(payload,'$.coverAssetId',$1)"
        } else {
            "CAST(jsonb_set(payload::jsonb,'{coverAssetId}',to_jsonb(CAST($1 AS TEXT)),true) AS TEXT)"
        };
        let update = format!("UPDATE asset_metadata_effective SET payload={replacement} WHERE asset_id IN ({bindings})");
        let mut query = sqlx::query(&update).bind(cover);
        for id in &ids { query = query.bind(id); }
        query.execute(&mut *tx).await?;
        let insert = format!("INSERT INTO asset_cover_links(asset_id,cover_asset_id)
            SELECT id,$1 FROM asset_registry WHERE id IN ({bindings})
            ON CONFLICT(asset_id) DO UPDATE SET cover_asset_id=excluded.cover_asset_id");
        let mut query = sqlx::query(&insert).bind(cover);
        for id in &ids { query = query.bind(id); }
        query.execute(&mut *tx).await?;
        let end: i64 = sqlx::query_scalar("UPDATE catalog_clock SET value=value+$1 WHERE id=1 RETURNING value")
            .bind(ids.len() as i64).fetch_one(&mut *tx).await?;
        let mut events = sqlx::QueryBuilder::<sqlx::Any>::new("INSERT INTO catalog_events(id,sample_id,action) ");
        events.push_values(ids.iter().enumerate(), |mut row, (index, id)| {
            row.push_bind(format!("{:020}", end - ids.len() as i64 + index as i64 + 1))
                .push_bind(id).push_bind("upsert");
        });
        crate::pack_registry::execute_batch(&mut events, &mut tx).await?;
        tx.commit().await?;
        count += ids.len() as u64;
    }
    Ok(count)
}

pub(crate) fn verified_source(value: &str) -> Result<url::Url> {
    let url = crate::sampledrive::safe_url(value)?;
    ensure!(url.scheme() == "https", "Cover source must use HTTPS");
    Ok(url)
}

pub(crate) async fn attach_verified(
    s: &AppState,
    pack: &str,
    title: &str,
    cover: &str,
    kind: &str,
    source: &str,
    image: &str,
) -> Result<u64> {
    ensure!(matches!(kind, "verified" | "archive"), "Invalid cover provenance");
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM packs WHERE id=$1 AND title=$2 AND status='published'")
        .bind(pack).bind(title).fetch_one(&s.db).await?;
    ensure!(active == 1, "Cover pack changed during verification");
    sqlx::query("INSERT INTO pack_web_covers(pack_id,title,cover_asset_id,source_url,image_url,state)
        VALUES($1,$2,$3,$4,$5,$6)
        ON CONFLICT(pack_id) DO UPDATE SET title=excluded.title,cover_asset_id=excluded.cover_asset_id,
        source_url=excluded.source_url,image_url=excluded.image_url,state=excluded.state,error=''
        WHERE pack_web_covers.state NOT IN ('archive','drive') OR
        (pack_web_covers.state='archive' AND excluded.state='archive')")
        .bind(pack).bind(title).bind(cover).bind(source).bind(image).bind(kind).execute(&s.db).await?;
    let Some(approved) = sqlx::query_scalar::<_, String>(
        "SELECT cover_asset_id FROM pack_web_covers WHERE pack_id=$1 AND state IN ('verified','archive','drive')")
        .bind(pack).fetch_optional(&s.db).await? else { return Ok(0); };
    publish_missing(s, pack, &approved).await
}
/// Until when the image search rests after Serper refused the key (ms).
pub(crate) static KEY_REFUSED_UNTIL: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Serper refuses a wrong key, or one out of credits, with 401/403 (429 when rate limited).
pub(crate) fn refused(error: &anyhow::Error) -> Option<u16> {
    let status = error.downcast_ref::<reqwest::Error>()?.status()?.as_u16();
    matches!(status, 401 | 403 | 429).then_some(status)
}

pub async fn work_one(s: &AppState) -> Result<()> {
    if !crate::covers::configured(s) {
        return Ok(());
    }
    if crate::routes::now() < KEY_REFUSED_UNTIL.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    let Some(api_key) = key(s).await? else {
        return Ok(());
    };
    let now = crate::routes::now();
    let today = chrono::Utc::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis();
    let used: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM pack_web_covers WHERE searched_at>=$1")
            .bind(today)
            .fetch_one(&s.db)
            .await?;
    if used >= 25 {
        return Ok(());
    }
    let row=sqlx::query("SELECT p.id,p.title FROM packs p LEFT JOIN pack_web_covers w ON w.pack_id=p.id WHERE p.status='published' AND EXISTS(SELECT 1 FROM samples WHERE pack_id=p.id AND status='published') AND (w.pack_id IS NULL OR (w.state NOT IN ('verified','archive','drive') AND (w.title!=p.title OR (w.state IN ('failed','local','retry') AND w.next_attempt<=$1)))) ORDER BY p.created_at DESC LIMIT 1").bind(now).fetch_optional(&s.db).await?;
    let Some(row) = row else { return Ok(()) };
    let pack: String = row.get("id");
    let title: String = row.get("title");
    // Wait for folder artwork normalization and avoid consuming search credits for packs with it.
    let assets = sqlx::query("SELECT id FROM asset_registry WHERE pack_id=$1 LIMIT 100")
        .bind(&pack)
        .fetch_all(&s.db)
        .await?;
    for asset in &assets {
        if crate::covers::drive_cover(s, &asset.get::<String, _>("id"))
            .await?
            .is_some()
            || crate::covers::matching(s, &asset.get::<String, _>("id"))
                .await?
                .iter()
                .any(|r| r.get::<String, _>("state") == "pending")
        {
            sqlx::query("INSERT INTO pack_web_covers(pack_id,title,state,next_attempt) VALUES($1,$2,'local',$3) ON CONFLICT(pack_id) DO UPDATE SET state='local',next_attempt=excluded.next_attempt WHERE pack_web_covers.state NOT IN ('verified','archive','drive')").bind(&pack).bind(&title).bind(now+86400*1000).execute(&s.db).await?;
            return Ok(());
        }
    }
    if sqlx::query("INSERT INTO pack_web_covers(pack_id,title,state,searched_at) VALUES($1,$2,'searching',$3) ON CONFLICT(pack_id) DO UPDATE SET title=excluded.title,state='searching',searched_at=excluded.searched_at WHERE pack_web_covers.state NOT IN ('verified','archive','drive','searching')").bind(&pack).bind(&title).bind(now).execute(&s.db).await?.rows_affected() == 0 {
        return Ok(());
    }
    // With the AI switched on: it writes the query and picks the real cover.
    let ai = crate::ai_router::task_ready(s, "covers").await.ok().flatten();
    let mut query = format!("\"{title}\" sample pack cover");
    if let Some((ai_key, model)) = &ai {
        if let Some(better) = crate::ai_jobs::cover_query(s, ai_key, model, &title).await {
            query = better;
        }
    }
    let result=async{
        let response=s.http.post("https://google.serper.dev/images").timeout(std::time::Duration::from_secs(30)).header("X-API-KEY",api_key).json(&json!({"q":query,"num":10})).send().await?.error_for_status()?;
        let bytes=crate::sampledrive::bounded_body(response,2*1024*1024).await?;let data:Value=serde_json::from_slice(&bytes)?;
        let mut count = 0;
        let items = data["images"].as_array().context("No image results")?.iter().take(10).collect::<Vec<_>>();
        let picked = match &ai {
            Some((ai_key, model)) => {
                let listed = items.iter().map(|i| (i["title"].as_str().unwrap_or("").to_owned(), i["source"].as_str().or(i["domain"].as_str()).unwrap_or("").to_owned())).collect::<Vec<_>>();
                crate::ai_jobs::pick_web_cover(s, ai_key, model, &title, &listed).await
            }
            None => None,
        };
        let mut chosen: Option<String> = None;
        for (index, item) in items.iter().enumerate() {
            let result_title = item["title"].as_str().unwrap_or("");
            if picked != Some(index) && !relevant(&title, result_title) { continue; }
            let Some(image) = item["imageUrl"].as_str() else { continue; };
            let Some(source) = item["link"].as_str() else { continue; };
            let (Ok(image), Ok(source)) = (crate::sampledrive::safe_url(image), crate::sampledrive::safe_url(source)) else { continue; };
            if image.scheme() != "https" || source.scheme() != "https" { continue; }
            sqlx::query("INSERT INTO pack_cover_candidates(pack_id,image_url,title,source_url) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                .bind(&pack).bind(image.as_str()).bind(result_title).bind(source.as_str()).execute(&s.db).await?;
            if picked == Some(index) {
                chosen = Some(image.to_string());
            }
            count += 1;
        }
        ensure!(count > 0, "No matching image candidates found");
        if let Some(url) = chosen {
            // The AI is sure: use it now. The other results stay for review.
            let adopted = async {
                let bytes = fetch_image(&url).await?;
                let cover = crate::covers::store(s, bytes).await?;
                crate::covers::select(s, crate::ai_jobs::AUTO_AI, &pack, true, Some(cover.clone())).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
                sqlx::query("UPDATE pack_web_covers SET state='verified',error='',cover_asset_id=$1 WHERE pack_id=$2").bind(&cover).bind(&pack).execute(&s.db).await?;
                let note = json!({"state": "found", "source": "web", "image": url, "coverAssetId": cover, "at": crate::routes::now()});
                sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES($1,'aiCover',$2,$3,$4) ON CONFLICT(logical_key,field) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at")
                    .bind(format!("pack:{pack}")).bind(note.to_string()).bind(crate::ai_jobs::AUTO_AI).bind(crate::routes::now()).execute(&s.db).await?;
                Ok::<_, anyhow::Error>(())
            }.await;
            if adopted.is_ok() {
                return Ok(());
            }
        }
        sqlx::query("UPDATE pack_web_covers SET state='review',error='' WHERE pack_id=$1 AND state='searching'")
            .bind(&pack).execute(&s.db).await?;
        Ok::<_, anyhow::Error>(())
    }.await;
    if let Err(e) = result {
        if let Some(status) = refused(&e) {
            // Not this pack's fault: rest, retry it with the others, and tell the team once.
            KEY_REFUSED_UNTIL.store(now + 6 * 3600 * 1000, std::sync::atomic::Ordering::Relaxed);
            let why = if status == 429 { "ส่งคำขอถี่เกินไป (429)" } else { "ปฏิเสธ key (อาจผิด หมดอายุ หรือเครดิตหมด)" };
            sqlx::query("UPDATE pack_web_covers SET state='failed',error=$1,next_attempt=0 WHERE pack_id=$2 AND state='searching'")
                .bind(format!("Serper refused the request ({status})"))
                .bind(&pack)
                .execute(&s.db)
                .await?;
            let _ = crate::admin_modules::raise(
                s,
                "covers",
                "warning",
                "หาปกจากเว็บไม่ได้: Serper ปฏิเสธคำขอ",
                &format!("Serper {why} ระบบจะลองใหม่ทุก 6 ชั่วโมง หรือทันทีเมื่อใส่ key ใหม่ใน Settings → การเชื่อมต่อ → Serper"),
                ("covers", "serper"),
                crate::rbac::Perm::Read,
                "covers.serper.refused",
            )
            .await;
            return Ok(());
        }
        sqlx::query(
            "UPDATE pack_web_covers SET state='failed',error=$1,next_attempt=$2 WHERE pack_id=$3 AND state='searching'",
        )
        .bind(e.to_string().chars().take(300).collect::<String>())
        .bind(now + 7 * 86400 * 1000)
        .bind(&pack)
        .execute(&s.db)
        .await?;
    }
    Ok(())
}
pub fn start(s: AppState) {
    tokio::spawn(async move {
        let _ = sqlx::query(
            "UPDATE pack_web_covers SET state='failed',next_attempt=0 WHERE state='searching'",
        )
        .execute(&s.db)
        .await;
        loop {
            if let Err(e) = work_one(&s).await {
                tracing::warn!(error=%e,"Cover search deferred");
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_full_pack_match() {
        assert!(relevant(
            "Brighter Days Future Bass Sample Pack",
            "Brighter Days Future Bass Sample Pack Cover"
        ));
        assert!(!relevant(
            "Brighter Days Future Bass Sample Pack",
            "Brighter Days Trap Drums"
        ));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Control {
    action: String,
    pack_id: Option<String>,
    image_url: Option<String>,
    query: Option<String>,
}

/// One image search result the owner can pick from.
#[derive(Debug, PartialEq)]
pub(crate) struct Candidate {
    pub(crate) image: String,
    pub(crate) title: String,
    pub(crate) source: String,
}

/// HTTPS image results from a Serper response, unfiltered: the owner chooses.
pub(crate) fn parse_candidates(data: &Value) -> Vec<Candidate> {
    data["images"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|item| {
            let image = crate::sampledrive::safe_url(item["imageUrl"].as_str()?).ok()?;
            let source = crate::sampledrive::safe_url(item["link"].as_str()?).ok()?;
            (image.scheme() == "https" && source.scheme() == "https").then(|| Candidate {
                image: image.to_string(),
                title: item["title"].as_str().unwrap_or("").chars().take(300).collect(),
                source: source.to_string(),
            })
        })
        .take(12)
        .collect()
}

pub(crate) fn serper_url() -> String {
    std::env::var("SERPER_IMAGES_URL").unwrap_or_else(|_| "https://google.serper.dev/images".into())
}

/// The search text for a pack: the owner's own words, or the pack title.
fn search_query(title: &str, custom: Option<&str>) -> Result<String, ApiError> {
    match custom.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) if q.chars().count() > 200 || q.chars().any(char::is_control) => {
            Err(ApiError::bad("Search text is too long"))
        }
        Some(q) => Ok(q.to_owned()),
        None => Ok(format!("\"{title}\" sample pack cover")),
    }
}

/// Download an image from a public URL, following up to 4 redirects; every hop
/// is re-checked against private networks (and DNS-pinned in `public_get`).
pub(crate) async fn fetch_image(url: &str) -> Result<Vec<u8>> {
    let mut url = crate::sampledrive::safe_url(url)?;
    for _ in 0..5 {
        let response = crate::sampledrive::public_get(&url, Arc::new(reqwest::cookie::Jar::default())).await?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .context("Redirect without a location")?;
            url = crate::sampledrive::safe_url(url.join(location)?.as_str())?;
            continue;
        }
        let response = response.error_for_status()?;
        return crate::sampledrive::bounded_body(response, 10 * 1024 * 1024).await;
    }
    anyhow::bail!("Too many redirects")
}

pub async fn control(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, role, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(input): Json<Control>,
) -> ApiResult<Json<Value>> {
    let pack = input.pack_id.as_deref().unwrap_or("");
    match input.action.as_str() {
        "retry" => {
            sqlx::query("UPDATE pack_web_covers SET next_attempt=0 WHERE state IN ('failed','local') AND ($1='' OR pack_id=$1)")
                .bind(pack)
                .execute(&s.db)
                .await?;
        }
        "search" => {
            if key(&s).await?.is_none() {
                return Err(ApiError::bad("Connect Serper before searching"));
            }
            work_one(&s).await?;
        }
        "candidates" => {
            let rows = sqlx::query("SELECT image_url,title,source_url FROM pack_cover_candidates WHERE pack_id=$1 LIMIT 12")
                .bind(pack)
                .fetch_all(&s.db)
                .await?;
            let candidates = rows
                .iter()
                .map(|r| json!({"url": r.get::<String, _>("image_url"), "title": r.get::<String, _>("title"), "source": r.get::<String, _>("source_url")}))
                .collect::<Vec<_>>();
            return Ok(Json(json!({ "candidates": candidates })));
        }
        // Search the web for this one pack now, with the owner's own words if given.
        "find" => {
            let title: String = sqlx::query_scalar("SELECT title FROM packs WHERE id=$1 AND status='published'")
                .bind(pack)
                .fetch_optional(&s.db)
                .await?
                .ok_or_else(ApiError::not_found)?;
            let query = search_query(&title, input.query.as_deref())?;
            let Some(api_key) = key(&s).await? else {
                return Err(ApiError::config("Serper image search"));
            };
            let response = s
                .http
                .post(serper_url())
                .timeout(std::time::Duration::from_secs(30))
                .header("X-API-KEY", api_key)
                .json(&json!({ "q": query, "num": 12 }))
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(serper_error)?;
            let bytes = crate::sampledrive::bounded_body(response, 2 * 1024 * 1024).await?;
            let data: Value = serde_json::from_slice(&bytes).map_err(anyhow::Error::from)?;
            let found = parse_candidates(&data);
            for c in &found {
                sqlx::query("INSERT INTO pack_cover_candidates(pack_id,image_url,title,source_url) VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                    .bind(pack)
                    .bind(&c.image)
                    .bind(&c.title)
                    .bind(&c.source)
                    .execute(&s.db)
                    .await?;
            }
            let candidates = found
                .iter()
                .map(|c| json!({ "url": c.image, "title": c.title, "source": c.source }))
                .collect::<Vec<_>>();
            return Ok(Json(json!({ "query": query, "candidates": candidates })));
        }
        "select" | "preview" | "import" => {
            if pack.is_empty() {
                return Err(ApiError::bad("Choose pack"));
            }
            let url = input.image_url.as_deref().ok_or_else(|| ApiError::bad("Choose an image"))?;
            // A pasted link may point anywhere public; a search pick must be one we returned.
            if input.action != "import"
                && sqlx::query("SELECT 1 FROM pack_cover_candidates WHERE pack_id=$1 AND image_url=$2")
                    .bind(pack)
                    .bind(url)
                    .fetch_optional(&s.db)
                    .await?
                    .is_none()
            {
                return Err(ApiError::bad("Unknown cover candidate"));
            }
            if input.action == "import" {
                let exists: Option<String> = sqlx::query_scalar("SELECT id FROM packs WHERE id=$1 AND status='published'")
                    .bind(pack)
                    .fetch_optional(&s.db)
                    .await?;
                exists.ok_or_else(ApiError::not_found)?;
            }
            let bytes = fetch_image(url)
                .await
                .map_err(|e| ApiError::bad(format!("Could not download the image: {e}")))?;
            if input.action == "preview" {
                use base64::Engine;
                let (small, _) = tokio::task::spawn_blocking(move || crate::covers::normalize(bytes))
                    .await
                    .map_err(anyhow::Error::from)?
                    .map_err(|e| ApiError::bad(format!("Not a usable image: {e}")))?;
                let encoded = base64::engine::general_purpose::STANDARD.encode(small);
                return Ok(Json(json!({ "url": format!("data:image/webp;base64,{encoded}") })));
            }
            let cover = crate::covers::store(&s, bytes)
                .await
                .map_err(|e| ApiError::bad(format!("Not a usable image: {e}")))?;
            let _ = crate::covers::select_pack(
                State(s.clone()),
                crate::rbac::Staff::internal(owner, role),
                axum::extract::Path(pack.to_owned()),
                Json(crate::covers::Selection { cover_asset_id: Some(cover.clone()) }),
            )
            .await?;
            return Ok(Json(json!({ "ok": true, "coverAssetId": cover })));
        }
        _ => return Err(ApiError::bad("Unknown cover action")),
    }
    Ok(Json(json!({ "ok": true })))
}

pub(crate) fn serper_error(error: reqwest::Error) -> ApiError {
    use axum::http::StatusCode;
    let rejected = matches!(error.status(), Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN));
    let (code, message) = if rejected {
        ("SEARCH_PROVIDER_REJECTED", "Serper rejected the search request. Check the API key and account credits.")
    } else {
        ("SEARCH_PROVIDER_UNAVAILABLE", "Serper search is temporarily unavailable.")
    };
    tracing::warn!(status=?error.status(), "Serper request failed");
    ApiError(StatusCode::SERVICE_UNAVAILABLE, code, message.into())
}

#[cfg(test)]
mod control_tests {
    use super::*;

    #[test]
    fn keeps_https_results_and_drops_private_or_incomplete_ones() {
        let data = json!({"images": [
            {"title": "Indie Chill Cover", "imageUrl": "https://img.example.com/a.jpg", "link": "https://shop.example.com/indie"},
            {"title": "internal", "imageUrl": "https://10.0.0.5/a.jpg", "link": "https://shop.example.com/x"},
            {"title": "no link", "imageUrl": "https://img.example.com/b.jpg"},
            {"title": "local", "imageUrl": "https://cdn.local/c.jpg", "link": "https://shop.example.com/y"}
        ]});
        assert_eq!(
            parse_candidates(&data),
            vec![Candidate {
                image: "https://img.example.com/a.jpg".into(),
                title: "Indie Chill Cover".into(),
                source: "https://shop.example.com/indie".into()
            }]
        );
        assert!(parse_candidates(&json!({})).is_empty());
    }

    #[test]
    fn search_text_defaults_to_the_pack_title() {
        assert_eq!(search_query("Indie Chill", None).unwrap(), "\"Indie Chill\" sample pack cover");
        assert_eq!(search_query("Indie Chill", Some("  ")).unwrap(), "\"Indie Chill\" sample pack cover");
        assert_eq!(search_query("x", Some(" Sample Magic Indie Chill ")).unwrap(), "Sample Magic Indie Chill");
        assert!(search_query("x", Some(&"a".repeat(201))).is_err());
    }
}
