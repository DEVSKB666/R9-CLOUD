//! Genre lives on the pack: every sound in it inherits the pack's genre unless the
//! owner set a genre on that one sound. A pack gets its genre from, in order:
//! the owner; the genre words in its title; a store listing found on the web
//! (Splice first, then anywhere); otherwise it waits for the owner.
//!
//! Stored without a schema change, as pack overrides in `metadata_overrides`:
//! `pack:<id>` / `genre` holds the genres (a JSON string, comma separated, the
//! same field the pack metadata editor already writes), and `updated_by` says who
//! set it ("auto:title", "auto:web" or the owner's user id). `pack:<id>` /
//! `genreLookup` records the last automatic lookup so it is not repeated.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::Result;
use axum::{
    extract::{Path, State},
    Json,
};
use r9_cloud_library::sound_types::{genre_names, genres_in_text, real_genres};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::HashMap;

/// How many genres one pack may carry.
const MAX_GENRES: usize = 3;
/// A pack whose lookup found nothing is tried again after this long.
const RETRY_AFTER_MS: i64 = 14 * 86_400_000;
pub(crate) const AUTO_TITLE: &str = "auto:title";
pub(crate) const AUTO_WEB: &str = "auto:web";
pub(crate) const AUTO_AI: &str = "auto:ai";

pub(crate) fn title_genres(title: &str) -> Vec<String> {
    genres_in_text(title).into_iter().take(MAX_GENRES).map(String::from).collect()
}

pub(crate) fn inherit(value: &mut Value, genre: &str) {
    value["genre"] = json!(genre);
    value["packGenre"] = json!(genre);
    if value.get("classification").is_some() {
        value["classification"]["genre"] = json!({"value":genre,"status":"pack","evidence":[]});
    }
}

/// The pack's genre string as sounds inherit it, if one has been set.
pub(crate) async fn pack_genre(s: &AppState, pack: &str) -> Result<Option<String>> {
    let value: Option<String> = sqlx::query_scalar("SELECT value FROM metadata_overrides WHERE logical_key=$1 AND field='genre'")
        .bind(format!("pack:{pack}"))
        .fetch_optional(&s.db)
        .await?;
    Ok(value
        .and_then(|v| serde_json::from_str::<String>(&v).ok())
        .map(|v| real_genres(&v).join(", "))
        .filter(|v| !v.is_empty()))
}

/// Re-derive every asset of a pack so sounds pick up its genre (and the desktop
/// catalog gets the change). Runs in the background: big packs have thousands.
pub async fn resync_pack(s: &AppState, pack: &str) -> Result<u64> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM asset_registry WHERE pack_id=$1")
        .bind(pack)
        .fetch_all(&s.db)
        .await?;
    for id in &ids {
        crate::metadata::sync_asset(s, id).await?;
    }
    Ok(ids.len() as u64)
}

pub(crate) fn spawn_resync(s: &AppState, pack: &str) {
    let (s, pack) = (s.clone(), pack.to_owned());
    tokio::spawn(async move {
        if let Err(error) = resync_pack(&s, &pack).await {
            tracing::warn!(%error, pack, "Pack genre resync deferred");
        }
    });
}

/// Store a pack's genres (and who decided them), mirror them on `packs.genre`,
/// and remember the lookup state.
pub(crate) async fn store(s: &AppState, pack: &str, genres: &[String], by: &str, lookup: Value) -> Result<bool> {
    let key = format!("pack:{pack}");
    let now = crate::routes::now();
    let mut tx = s.db.begin().await?;
    // Serialize manual and automatic choices even when the lookup used the web
    // and an admin saved a choice while the request was running.
    let exists = sqlx::query("UPDATE packs SET genre=genre WHERE id=$1")
        .bind(pack).execute(&mut *tx).await?.rows_affected() > 0;
    if !exists {
        return Ok(false);
    }
    if by.starts_with("auto:") {
        let current: Option<String> = sqlx::query_scalar(
            "SELECT updated_by FROM metadata_overrides WHERE logical_key=$1 AND field='genre'",
        ).bind(&key).fetch_optional(&mut *tx).await?;
        if current.is_some_and(|owner| !owner.starts_with("auto:")) {
            return Ok(false);
        }
    }
    if genres.is_empty() {
        sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 AND field='genre'")
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE packs SET genre='Electronic' WHERE id=$1").bind(pack).execute(&mut *tx).await?;
    } else {
        let joined = genres.join(", ");
        sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES($1,'genre',$2,$3,$4) ON CONFLICT(logical_key,field) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at")
            .bind(&key)
            .bind(json!(joined).to_string())
            .bind(by)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE packs SET genre=$1 WHERE id=$2").bind(&joined).bind(pack).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES($1,'genreLookup',$2,$3,$4) ON CONFLICT(logical_key,field) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at")
        .bind(&key)
        .bind(lookup.to_string())
        .bind(by)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// The vocabulary the owner picks from.
pub async fn options(_staff: crate::rbac::Staff<crate::rbac::perm::Read>) -> Json<Value> {
    Json(json!({ "genres": genre_names().collect::<Vec<_>>() }))
}

/// Every published pack with its genre and where it came from.
pub async fn list(State(s): State<AppState>, _staff: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(&format!(
        "SELECT p.id,p.title,g.value AS genre,g.updated_by AS genre_by,l.value AS lookup,
         (SELECT COUNT(*) FROM samples x WHERE x.pack_id=p.id AND x.status='published') AS sounds
         FROM packs p
         LEFT JOIN metadata_overrides g ON g.logical_key='pack:'||p.id AND g.field='genre'
         LEFT JOIN metadata_overrides l ON l.logical_key='pack:'||p.id AND l.field='genreLookup'
         WHERE p.status='published' AND NOT {leftover} ORDER BY p.title",
        leftover = crate::pack_registry::LEFTOVER_PACK,
    ))
    .fetch_all(&s.db)
    .await?;
    let packs = rows
        .iter()
        .map(|r| {
            let genres = r
                .try_get::<Option<String>, _>("genre")
                .ok()
                .flatten()
                .and_then(|v| serde_json::from_str::<String>(&v).ok())
                .map(|v| real_genres(&v))
                .unwrap_or_default();
            let by = r.try_get::<Option<String>, _>("genre_by").ok().flatten().unwrap_or_default();
            let lookup: Value = r
                .try_get::<Option<String>, _>("lookup")
                .ok()
                .flatten()
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or(Value::Null);
            let source = match by.as_str() {
                _ if genres.is_empty() => "",
                AUTO_TITLE => "title",
                AUTO_WEB => "web",
                AUTO_AI => "ai",
                _ => "admin",
            };
            json!({
                "id": r.get::<String, _>("id"),
                "title": r.get::<String, _>("title"),
                "sounds": r.get::<i64, _>("sounds"),
                "genres": genres,
                "source": source,
                "evidence": lookup["evidence"],
                "reason": lookup["reason"],
                "lookup": lookup["state"],
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "packs": packs,
        "webLookup": crate::cover_search::key(&s).await?.is_some(),
        "aiLookup": crate::ai_router::ready(&s).await?.is_some(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choice {
    genres: Vec<String>,
}

/// Owner picks the pack's genres from the vocabulary; an empty list hands it back
/// to the automatic lookup.
pub async fn set(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Path(pack): Path<String>,
    Json(input): Json<Choice>,
) -> ApiResult<Json<Value>> {
    let mut genres: Vec<String> = Vec::new();
    for g in &input.genres {
        let known = genre_names().find(|n| *n == g.trim()).ok_or_else(|| ApiError::bad(format!("Unknown genre: {g}")))?;
        if !genres.iter().any(|x| x == known) {
            genres.push(known.to_owned());
        }
    }
    if genres.len() > MAX_GENRES {
        return Err(ApiError::bad("Choose at most 3 genres"));
    }
    let before = sqlx::query_scalar::<_, String>("SELECT genre FROM packs WHERE id=$1")
        .bind(&pack)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let lookup = if genres.is_empty() { json!({"state": "pending"}) } else { json!({"state": "admin"}) };
    if !store(&s, &pack, &genres, &owner.sub, lookup).await? {
        return Err(ApiError::not_found());
    }
    let mut tx = s.db.begin().await?;
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "pack.genre",
        &pack,
        json!({ "genre": before }),
        json!({ "genres": genres }),
        "Pack genre set for all its sounds",
    )
    .await?;
    tx.commit().await?;
    spawn_resync(&s, &pack);
    Ok(Json(json!({ "genres": genres })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Lookup {
    pack_id: String,
}

/// Run the automatic lookup for one pack now (it never replaces an owner's choice).
pub async fn lookup_now(
    State(s): State<AppState>,
    _staff: crate::rbac::Staff<crate::rbac::perm::CatalogWrite>,
    Json(input): Json<Lookup>,
) -> ApiResult<Json<Value>> {
    let title = sqlx::query_scalar::<_, String>("SELECT title FROM packs WHERE id=$1")
        .bind(&input.pack_id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let ai = crate::ai_router::ready(&s).await?.is_some();
    let result = run_lookup(&s, &input.pack_id, &title).await.map_err(|error| {
        if error.is::<crate::ai_router::Refused>() {
            return crate::ai_router::router_error(error);
        }
        if error.downcast_ref::<reqwest::Error>().is_none() {
            return error.into();
        }
        if ai {
            crate::ai_router::router_error(error)
        } else {
            crate::cover_search::serper_error(error.downcast::<reqwest::Error>().expect("checked above"))
        }
    })?;
    Ok(Json(result))
}

/// Forget earlier "not found" lookups of packs that still have no genre, so the
/// worker tries them again (after a new AI model or key, or on the owner's request).
pub(crate) async fn retry_waiting(s: &AppState) -> Result<u64> {
    Ok(sqlx::query(
        "DELETE FROM metadata_overrides WHERE field='genreLookup' AND logical_key LIKE 'pack:%'
         AND NOT EXISTS(SELECT 1 FROM metadata_overrides g WHERE g.logical_key=metadata_overrides.logical_key AND g.field='genre')",
    )
    .execute(&s.db)
    .await?
    .rows_affected())
}

/// Owner: look again for every pack that still has no genre.
pub async fn retry(State(s): State<AppState>, _staff: crate::rbac::Staff<crate::rbac::perm::CatalogWrite>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "queued": retry_waiting(&s).await? })))
}

/// One web result: what a search engine shows for a page.
#[derive(Debug, Clone)]
pub(crate) struct Hit {
    pub title: String,
    pub snippet: String,
    pub link: String,
}

fn host(link: &str) -> String {
    url::Url::parse(link).ok().filter(|url| url.scheme() == "https")
        .and_then(|url| url.host_str().map(|host| host.trim_start_matches("www.").to_owned()))
        .unwrap_or_default()
}

/// Whether a result is about this pack: most of the title's distinctive words appear in it.
fn about_pack(title: &str, hit: &Hit) -> bool {
    let words: Vec<String> = r9_cloud_library::sound_types::tokens(title)
        .into_iter()
        .filter(|w| w.len() > 1 && !matches!(w.as_str(), "sample" | "samples" | "pack" | "vol" | "the" | "and" | "sounds" | "splice"))
        .collect();
    if words.is_empty() {
        return false;
    }
    let text: std::collections::HashSet<String> =
        r9_cloud_library::sound_types::tokens(&format!("{} {}", hit.title, hit.link)).into_iter().collect();
    words.iter().filter(|w| text.contains(*w)).count() * 4 >= words.len() * 3
}

/// Genres the web agrees on for a pack. A store page that is clearly about the
/// pack (Splice counts double) is evidence; a genre needs two votes.
pub(crate) fn decide(title: &str, hits: &[Hit]) -> Option<(Vec<String>, String)> {
    let mut votes: HashMap<&'static str, u32> = HashMap::new();
    let mut evidence: HashMap<&'static str, String> = HashMap::new();
    let mut counted = std::collections::HashSet::new();
    for hit in hits.iter().filter(|h| about_pack(title, h)) {
        let host = host(&hit.link);
        if host.is_empty() {
            continue;
        }
        let splice = host == "splice.com" || host.ends_with(".splice.com");
        let weight = if splice { 2 } else { 1 };
        let source = if splice { "splice.com" } else { host.as_str() };
        for g in genres_in_text(&format!("{} {}", hit.title, hit.snippet)) {
            if counted.insert((g, source.to_owned())) {
                *votes.entry(g).or_default() += weight;
                evidence.entry(g).or_insert_with(|| hit.link.clone());
            }
        }
    }
    let mut ranked: Vec<(&'static str, u32)> = votes.into_iter().filter(|(_, v)| *v >= 2).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let top = ranked.first()?.1;
    // Keep the clear winners only: a genre needs at least half the top score.
    let genres: Vec<String> = ranked.iter().filter(|(_, v)| v * 2 >= top).take(2).map(|(g, _)| (*g).to_owned()).collect();
    let link = evidence.get(ranked[0].0).cloned().unwrap_or_default();
    Some((genres, link))
}

async fn web_search(s: &AppState, api_key: &str, query: &str) -> Result<Vec<Hit>> {
    let url = std::env::var("SERPER_SEARCH_URL").unwrap_or_else(|_| "https://google.serper.dev/search".into());
    let response = s
        .http
        .post(url)
        .timeout(std::time::Duration::from_secs(30))
        .header("X-API-KEY", api_key)
        .json(&json!({ "q": query, "num": 10 }))
        .send()
        .await?
        .error_for_status()?;
    let bytes = crate::sampledrive::bounded_body(response, 2 * 1024 * 1024).await?;
    let data: Value = serde_json::from_slice(&bytes)?;
    Ok(data["organic"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|r| Hit {
            title: r["title"].as_str().unwrap_or("").to_owned(),
            snippet: r["snippet"].as_str().unwrap_or("").to_owned(),
            link: r["link"].as_str().unwrap_or("").to_owned(),
        })
        .collect())
}

/// Title words first (free), then Splice, then the wider web. Never overrides the owner.
async fn run_lookup(s: &AppState, pack: &str, title: &str) -> Result<Value> {
    let by: Option<String> = sqlx::query_scalar("SELECT updated_by FROM metadata_overrides WHERE logical_key=$1 AND field='genre'")
        .bind(format!("pack:{pack}"))
        .fetch_optional(&s.db)
        .await?;
    if by.as_deref().is_some_and(|b| !b.starts_with("auto:")) {
        return Ok(json!({ "state": "admin" }));
    }
    let from_title = title_genres(title);
    if !from_title.is_empty() {
        let lookup = json!({ "state": "found", "source": "title", "at": crate::routes::now() });
        if !store(s, pack, &from_title, AUTO_TITLE, lookup).await? {
            return Ok(json!({ "state": "admin" }));
        }
        spawn_resync(s, pack);
        return Ok(json!({ "state": "found", "source": "title", "genres": from_title }));
    }
    let ai = crate::ai_router::task_ready(s, "genre").await?;
    if let Some((api_key, model)) = &ai {
        if let Some(verdict) = crate::ai_router::classify_pack(s, api_key, model, pack, title).await? {
            let lookup = json!({ "state": "found", "source": "ai", "model": model, "reason": verdict.reason, "at": crate::routes::now() });
            if !store(s, pack, &verdict.genres, AUTO_AI, lookup).await? {
                return Ok(json!({ "state": "admin" }));
            }
            spawn_resync(s, pack);
            return Ok(json!({ "state": "found", "source": "ai", "genres": verdict.genres, "reason": verdict.reason }));
        }
    }
    let Some(api_key) = crate::cover_search::key(s).await? else {
        let reason = if ai.is_some() { "not-found" } else { "no-lookup" };
        let lookup = json!({ "state": "none", "reason": reason, "at": crate::routes::now() });
        let stored = store(s, pack, &[], AUTO_WEB, lookup).await?;
        return Ok(if stored { json!({ "state": "none", "reason": reason }) } else { json!({"state":"admin"}) });
    };
    let mut hits = web_search(s, &api_key, &format!("site:splice.com \"{title}\"")).await?;
    let mut decided = decide(title, &hits);
    if decided.is_none() {
        hits.extend(web_search(s, &api_key, &format!("\"{title}\" sample pack genre")).await?);
        decided = decide(title, &hits);
    }
    match decided {
        Some((genres, evidence)) => {
            let lookup = json!({ "state": "found", "source": "web", "evidence": evidence, "at": crate::routes::now() });
            if !store(s, pack, &genres, AUTO_WEB, lookup).await? {
                return Ok(json!({ "state": "admin" }));
            }
            spawn_resync(s, pack);
            Ok(json!({ "state": "found", "source": "web", "genres": genres, "evidence": evidence }))
        }
        None => {
            let lookup = json!({ "state": "none", "reason": "not-found", "at": crate::routes::now() });
            let stored = store(s, pack, &[], AUTO_WEB, lookup).await?;
            Ok(if stored { json!({ "state": "none", "reason": "not-found" }) } else { json!({"state":"admin"}) })
        }
    }
}

/// The next published pack that has no genre and no recent lookup.
async fn next_pack(s: &AppState, web_allowed: bool) -> Result<Option<(String, String)>> {
    let rows = sqlx::query(&format!(
        "SELECT p.id,p.title,l.value AS lookup FROM packs p
         LEFT JOIN metadata_overrides g ON g.logical_key='pack:'||p.id AND g.field='genre'
         LEFT JOIN metadata_overrides l ON l.logical_key='pack:'||p.id AND l.field='genreLookup'
         WHERE p.status='published' AND NOT {leftover} AND g.logical_key IS NULL ORDER BY p.created_at DESC",
        leftover = crate::pack_registry::LEFTOVER_PACK,
    ))
    .fetch_all(&s.db)
    .await?;
    let now = crate::routes::now();
    let mut web_candidate = None;
    for r in &rows {
        let pack = r.get::<String, _>("id");
        let title = r.get::<String, _>("title");
        if !genres_in_text(&title).is_empty() {
            return Ok(Some((pack, title)));
        }
        if !web_allowed || web_candidate.is_some() {
            continue;
        }
        let lookup: Value = r
            .try_get::<Option<String>, _>("lookup")
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or(Value::Null);
        let due = match lookup["state"].as_str() {
            None | Some("pending") => true,
            Some("none") => lookup["at"].as_i64().is_none_or(|at| now - at > RETRY_AFTER_MS),
            _ => false,
        };
        if due {
            web_candidate = Some((pack, title));
        }
    }
    Ok(web_candidate)
}

/// Background: give every new pack a genre without the owner having to.
pub fn start(s: AppState) {
    tokio::spawn(async move {
        use std::time::Duration;
        use tokio::time::Instant;

        let mut retry_web_at = Instant::now();
        loop {
            match next_pack(&s, Instant::now() >= retry_web_at).await {
                Ok(Some((pack, title))) => {
                    if let Err(error) = run_lookup(&s, &pack, &title).await {
                        tracing::warn!(%error, pack, "Pack genre lookup deferred");
                        retry_web_at = Instant::now() + Duration::from_secs(300);
                    }
                    tokio::time::sleep(Duration::from_secs(20)).await;
                }
                Ok(None) => tokio::time::sleep(Duration::from_secs(60)).await,
                Err(error) => {
                    tracing::warn!(%error, "Pack genre lookup deferred");
                    tokio::time::sleep(Duration::from_secs(300)).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(title: &str, snippet: &str, link: &str) -> Hit {
        Hit { title: title.into(), snippet: snippet.into(), link: link.into() }
    }

    #[test]
    fn a_splice_page_about_the_pack_decides() {
        let hits = [
            hit("Indie Chill - Sample Magic | Splice", "Laid-back lo-fi and dream pop guitars, keys and beats", "https://splice.com/sounds/packs/sample-magic/indie-chill"),
            hit("Top 10 trap packs", "trap trap trap", "https://blog.example.com/trap"),
        ];
        let (genres, evidence) = decide("Sample Magic - Indie Chill", &hits).unwrap();
        assert_eq!(genres, ["Dream Pop", "Lo-fi"]);
        assert!(evidence.contains("splice.com"));
    }

    #[test]
    fn unrelated_pages_and_single_mentions_do_not_decide() {
        let hits = [
            hit("Best house samples", "house", "https://example.com/house"),
            hit("Lenno Sample Pack | Loopmasters", "Melodic loops", "https://loopmasters.com/lenno"),
            hit("Lenno - remix", "a disco edit", "https://music.example.com/lenno"),
            hit("Splice Sounds Lenno Sample Pack", "Melodic dubstep", "https://notsplice.com/lenno"),
            hit("Splice Sounds Lenno Sample Pack", "Melodic dubstep", "https://www.notsplice.com/lenno?ref=second-query"),
        ];
        assert_eq!(decide("Splice Sounds Lenno Sample Pack", &hits), None, "one non-Splice mention is not enough");
    }

    #[test]
    fn two_sources_agreeing_decide() {
        let hits = [
            hit("ROY KNOX Forged Harmonies", "Melodic dubstep and future bass sounds", "https://shop.example.com/roy-knox-forged-harmonies"),
            hit("Forged Harmonies by ROY KNOX", "future bass sample pack", "https://other.example.com/forged-harmonies"),
        ];
        assert_eq!(decide("ROY KNOX Forged Harmonies Sample Pack", &hits).unwrap().0, ["Future Bass"]);
    }

    #[tokio::test]
    async fn title_classification_keeps_working_during_web_backoff_and_respects_manual_genres() {
        let (_dir, s) = crate::security_tests::setup().await;
        sqlx::query("INSERT INTO packs(id,title,status,created_at) VALUES
            ('work-first','Named Example','published',200),
            ('from-title','Deep House Pack','published',100)")
            .execute(&s.db).await.unwrap();
        assert_eq!(next_pack(&s, false).await.unwrap().unwrap().0, "from-title");
        assert_eq!(next_pack(&s, true).await.unwrap().unwrap().0, "from-title");
        let manual = ["Trap".to_owned()];
        assert!(store(&s, "from-title", &manual, "owner", json!({"state":"admin"})).await.unwrap());
        assert!(!store(&s, "from-title", &["House".to_owned()], AUTO_WEB, json!({"state":"found"})).await.unwrap());
        assert_eq!(pack_genre(&s, "from-title").await.unwrap().as_deref(), Some("Trap"));
        assert!(next_pack(&s, false).await.unwrap().is_none());
        assert_eq!(next_pack(&s, true).await.unwrap().unwrap().0, "work-first");
    }
}
