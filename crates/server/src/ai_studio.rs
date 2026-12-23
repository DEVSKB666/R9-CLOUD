//! AI studio: the weekly collection the AI drafts from popular and new sounds
//! (the team publishes it; the app shows only published ones), and a daily
//! summary of the service sent to Discord.
//!
//! Both run in the background worker, once per period: a row in
//! `scheduled_runs` claims the period so restarts and other processes never
//! send twice.

use crate::{
    ai_router::{chat, task_ready},
    error::{ApiError, ApiResult},
    rbac::{perm, Perm, Staff},
    AppState,
};
use anyhow::Result;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::{Datelike, Timelike};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::{HashMap, HashSet};

/// Thailand, where the team reads the summary over breakfast.
const BANGKOK: i32 = 7 * 3600;
const DIGEST_HOUR: u32 = 8;
const COLLECTION_HOUR: u32 = 9;
const MIN_ITEMS: usize = 8;
const MAX_ITEMS: usize = 24;

fn local_now() -> chrono::DateTime<chrono::FixedOffset> {
    chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(BANGKOK).expect("fixed offset"))
}

/// Claim a period once; false when it was already done.
async fn claim(s: &AppState, key: &str) -> Result<bool> {
    let done = sqlx::query("INSERT INTO scheduled_runs(run_key,done_at) VALUES($1,$2) ON CONFLICT(run_key) DO NOTHING")
        .bind(key)
        .bind(crate::routes::now())
        .execute(&s.db)
        .await?
        .rows_affected();
    Ok(done == 1)
}

async fn release(s: &AppState, key: &str) {
    let _ = sqlx::query("DELETE FROM scheduled_runs WHERE run_key=$1").bind(key).execute(&s.db).await;
}

// ------------------------------------------------------------ collections

#[derive(Debug, PartialEq)]
pub(crate) struct Draft {
    pub title: String,
    pub description: String,
    pub items: Vec<usize>,
}

fn clean(text: &str, max: usize) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = !text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control) && !text.contains("http") && !text.contains('<');
    ok.then_some(text)
}

/// The AI's pick, checked: a short title and description, and 8–24 distinct
/// sounds from the list it was given.
pub(crate) fn parse_draft(content: &str, listed: usize) -> Option<Draft> {
    let start = content.find('{')?;
    let end = content.rfind('}')?;
    let v: Value = serde_json::from_str(content.get(start..=end)?).ok()?;
    if v["confidence"].as_f64().unwrap_or(0.0) < 0.6 {
        return None;
    }
    let title = clean(v["title"].as_str()?, 60)?;
    let description = clean(v["description"].as_str().unwrap_or(""), 240).unwrap_or_default();
    let mut seen = HashSet::new();
    let items: Vec<usize> = v["items"]
        .as_array()?
        .iter()
        .filter_map(Value::as_u64)
        .map(|i| i as usize)
        .filter(|i| *i < listed && seen.insert(*i))
        .take(MAX_ITEMS)
        .collect();
    (items.len() >= MIN_ITEMS).then_some(Draft { title, description, items })
}

struct Candidate {
    id: String,
    line: String,
}

/// Sounds people played or downloaded lately first, then the newest; none
/// that a collection of the last four weeks already used.
async fn candidates(s: &AppState) -> Result<Vec<Candidate>> {
    let now = crate::routes::now();
    let recent: Vec<String> = sqlx::query_scalar("SELECT sample_ids FROM featured_collections WHERE created_at>=$1")
        .bind(now - 28 * 86_400_000)
        .fetch_all(&s.db)
        .await?;
    let used: HashSet<String> = recent.iter().flat_map(|ids| serde_json::from_str::<Vec<String>>(ids).unwrap_or_default()).collect();
    let rows = sqlx::query(
        "SELECT s.id,s.name,s.genre,s.instrument,s.kind,s.bpm,s.audio_key,p.title,count(e.id) AS plays,s.created_at
         FROM samples s JOIN packs p ON p.id=s.pack_id
         LEFT JOIN usage_events e ON e.sample_id=s.id AND e.created_at>=$1
         WHERE s.status='published' AND p.status='published'
         GROUP BY s.id,s.name,s.genre,s.instrument,s.kind,s.bpm,s.audio_key,p.title,s.created_at
         ORDER BY count(e.id) DESC, s.created_at DESC LIMIT 400",
    )
    .bind(now - 14 * 86_400_000)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .iter()
        .filter(|r| !used.contains(&r.get::<String, _>("id")))
        .take(150)
        .map(|r| {
            let bpm = r.try_get::<Option<f64>, _>("bpm").ok().flatten().map(|b| format!("{b:.0} BPM")).unwrap_or_default();
            let key = r.try_get::<Option<String>, _>("audio_key").ok().flatten().unwrap_or_default();
            Candidate {
                id: r.get("id"),
                line: format!(
                    "{} | {} | {} | {} | {} | {} | {}",
                    r.get::<String, _>("name"),
                    r.get::<String, _>("genre"),
                    r.get::<String, _>("instrument"),
                    r.get::<String, _>("kind"),
                    bpm,
                    key,
                    r.get::<String, _>("title"),
                ),
            }
        })
        .collect())
}

/// Ask the AI for this week's collection and keep it as a draft for the team.
pub(crate) async fn draft_collection(s: &AppState, key: &str, model: &str, actor: &str) -> Result<Option<String>> {
    let list = candidates(s).await?;
    if list.len() < MIN_ITEMS {
        return Ok(None);
    }
    let system = "You curate a weekly collection of sounds for music producers from a numbered list (name | genre | instrument | kind | tempo | key | pack). \
        Choose one clear theme (a genre, a mood or a use such as a drum kit for a style) and 12-24 sounds from the list that work together; \
        keep tempo and key consistent where it matters. Write the title (at most 60 characters) and a one-sentence description (at most 200 characters) in natural Thai, \
        keeping genre, instrument and sound names in English. \
        Reply with JSON only: {\"title\": \"...\", \"description\": \"...\", \"items\": [numbers], \"confidence\": 0.0-1.0}.";
    let user = list.iter().enumerate().map(|(i, c)| format!("{i}. {}", c.line)).collect::<Vec<_>>().join("\n");
    let content = chat(s, key, model, system, &user, 700).await?;
    let Some(draft) = parse_draft(&content, list.len()) else {
        return Ok(None);
    };
    let ids: Vec<&str> = draft.items.iter().map(|&i| list[i].id.as_str()).collect();
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO featured_collections(id,title,description,sample_ids,status,source,model,created_by,created_at) VALUES($1,$2,$3,$4,'draft','ai',$5,$6,$7)")
        .bind(&id)
        .bind(&draft.title)
        .bind(&draft.description)
        .bind(json!(ids).to_string())
        .bind(model)
        .bind(actor)
        .bind(crate::routes::now())
        .execute(&s.db)
        .await?;
    let _ = crate::admin_modules::raise(
        s,
        "ai",
        "info",
        &format!("AI ร่างคอลเลกชันใหม่: {}", draft.title),
        &format!("{} เสียง ตรวจและกดเผยแพร่ได้ที่ Settings → AI → คอลเลกชัน", ids.len()),
        ("collection", &id),
        Perm::Read,
        &format!("collection:{id}"),
    )
    .await;
    s.events.publish_ephemeral("ai.updated", Perm::Read, json!({ "job": "collections" }));
    Ok(Some(id))
}

async fn collection_json(s: &AppState, row: &sqlx::any::AnyRow, with_samples: bool) -> Result<Value> {
    let ids: Vec<String> = serde_json::from_str(&row.get::<String, _>("sample_ids")).unwrap_or_default();
    let mut live = Vec::new();
    let mut samples = Vec::new();
    for id in &ids {
        if let Some(r) = sqlx::query("SELECT s.name,p.title FROM samples s JOIN packs p ON p.id=s.pack_id WHERE s.id=$1 AND s.status='published'").bind(id).fetch_optional(&s.db).await? {
            live.push(id.clone());
            if with_samples {
                samples.push(json!({"id": id, "name": r.get::<String, _>("name"), "pack": r.get::<String, _>("title")}));
            }
        }
    }
    let mut out = json!({
        "id": row.get::<String, _>("id"),
        "title": row.get::<String, _>("title"),
        "description": row.get::<String, _>("description"),
        "sampleIds": live,
        "status": row.get::<String, _>("status"),
        "source": row.get::<String, _>("source"),
        "createdAt": row.get::<i64, _>("created_at"),
        "publishedAt": row.try_get::<Option<i64>, _>("published_at").ok().flatten(),
    });
    if with_samples {
        out["samples"] = json!(samples);
    }
    Ok(out)
}

/// `GET /v1/collections/featured`: what the team published, newest first.
pub async fn featured(State(s): State<AppState>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM featured_collections WHERE status='published' ORDER BY published_at DESC LIMIT 6").fetch_all(&s.db).await?;
    let mut out = Vec::new();
    for row in &rows {
        let c = collection_json(&s, row, false).await?;
        if c["sampleIds"].as_array().is_some_and(|ids| !ids.is_empty()) {
            out.push(c);
        }
    }
    Ok(Json(json!({ "collections": out })))
}

/// `GET /v1/admin/collections`: drafts, published and archived, with their sounds.
pub async fn list(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM featured_collections ORDER BY created_at DESC LIMIT 30").fetch_all(&s.db).await?;
    let mut out = Vec::new();
    for row in &rows {
        out.push(collection_json(&s, row, true).await?);
    }
    Ok(Json(json!({ "collections": out })))
}

/// `POST /v1/admin/collections/generate`: ask the AI for a draft now.
pub async fn generate(State(s): State<AppState>, Staff(actor, ..): Staff<perm::CatalogWrite>) -> ApiResult<Json<Value>> {
    let Some((key, model)) = task_ready(&s, "collections").await.map_err(crate::ai_router::router_error)? else {
        return Err(ApiError(StatusCode::CONFLICT, "AI_OFF", "Turn on AI collections and connect 9router first".into()));
    };
    match draft_collection(&s, &key, &model, &actor.sub).await.map_err(crate::ai_router::router_error)? {
        Some(id) => Ok(Json(json!({ "id": id }))),
        None => Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "AI_NO_COLLECTION", "The AI could not put a collection together from the current sounds. Try again later.".into())),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActInput {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

/// `POST /v1/admin/collections/{id}/{publish|archive|update}`.
pub async fn act(
    State(s): State<AppState>,
    Staff(actor, ..): Staff<perm::CatalogWrite>,
    Path((id, action)): Path<(String, String)>,
    Json(input): Json<ActInput>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query("SELECT * FROM featured_collections WHERE id=$1").bind(&id).fetch_optional(&s.db).await?.ok_or_else(ApiError::not_found)?;
    let before = row.get::<String, _>("status");
    let now = crate::routes::now();
    match action.as_str() {
        "publish" => {
            sqlx::query("UPDATE featured_collections SET status='published',published_at=$1 WHERE id=$2").bind(now).bind(&id).execute(&s.db).await?;
        }
        "archive" => {
            sqlx::query("UPDATE featured_collections SET status='archived' WHERE id=$1").bind(&id).execute(&s.db).await?;
        }
        "update" => {
            let title = input.title.as_deref().and_then(|t| clean(t, 60)).ok_or_else(|| ApiError::bad("Title must be 1–60 characters"))?;
            let description = match input.description.as_deref() {
                Some(d) if !d.trim().is_empty() => clean(d, 240).ok_or_else(|| ApiError::bad("Description must be at most 240 characters"))?,
                _ => String::new(),
            };
            sqlx::query("UPDATE featured_collections SET title=$1,description=$2 WHERE id=$3").bind(&title).bind(&description).bind(&id).execute(&s.db).await?;
        }
        _ => return Err(ApiError::not_found()),
    }
    crate::admin::audit_now(&s, &actor.sub, &format!("collection.{action}"), &id, json!({"was": before}), "Featured collection changed").await?;
    s.events.publish_ephemeral("ai.updated", Perm::Read, json!({ "job": "collections" }));
    Ok(Json(json!({ "ok": true })))
}

// ------------------------------------------------------------ daily digest

#[derive(Debug, Default)]
pub(crate) struct Digest {
    pub date: String,
    pub new_users: i64,
    pub listeners: i64,
    pub streams: i64,
    pub downloads: i64,
    pub failed_jobs: i64,
    pub ai: Vec<(String, i64)>,
    pub ai_calls: i64,
    pub ai_limit: i64,
    pub critical: i64,
    pub warnings: i64,
    pub covers_to_review: i64,
    pub drafts: i64,
}

fn ai_label(field: &str) -> &str {
    match field {
        "genreLookup" => "แนวเพลง",
        "aiDescribe" => "คำอธิบาย",
        "aiThai" => "แปลไทย",
        "aiArtist" => "ศิลปิน",
        "aiSound" => "หมวดเสียง",
        "aiCover" => "ปกแพ็ก",
        other => other,
    }
}

/// The message as the team reads it in Discord.
pub(crate) fn digest_text(d: &Digest) -> String {
    let mut lines = vec![format!("**สรุป R9 CLOUD ประจำวัน {}** (24 ชั่วโมงที่ผ่านมา)", d.date)];
    lines.push(format!("ผู้ใช้ใหม่ {} คน · ผู้ฟัง {} คน · เล่น {} ครั้ง · ดาวน์โหลด {} ครั้ง", d.new_users, d.listeners, d.streams, d.downloads));
    let ai = if d.ai.is_empty() { "ยังไม่มีผลใหม่".to_owned() } else { d.ai.iter().map(|(f, n)| format!("{} {}", ai_label(f), n)).collect::<Vec<_>>().join(", ") };
    lines.push(format!("AI: {ai} (เรียกใช้วันนี้ {}/{} ครั้ง)", d.ai_calls, d.ai_limit));
    let mut todo = Vec::new();
    if d.failed_jobs > 0 {
        todo.push(format!("งานล้มเหลว {} งาน", d.failed_jobs));
    }
    if d.covers_to_review > 0 {
        todo.push(format!("ปกรอตรวจ {} แพ็ก", d.covers_to_review));
    }
    if d.drafts > 0 {
        todo.push(format!("คอลเลกชันรอเผยแพร่ {} ชุด", d.drafts));
    }
    if d.critical + d.warnings > 0 {
        todo.push(format!("แจ้งเตือนวิกฤต {} · เตือน {}", d.critical, d.warnings));
    }
    lines.push(if todo.is_empty() { "ไม่มีเรื่องที่ต้องจัดการ".to_owned() } else { format!("ต้องดู: {}", todo.join(" · ")) });
    lines.join("\n")
}

async fn count(s: &AppState, sql: &str, since: i64) -> Result<i64> {
    Ok(sqlx::query_scalar::<_, i64>(sql).bind(since).fetch_one(&s.db).await?)
}

pub(crate) async fn collect_digest(s: &AppState) -> Result<Digest> {
    let since = crate::routes::now() - 86_400_000;
    let mut d = Digest { date: local_now().format("%-d/%-m/%Y").to_string(), ..Digest::default() };
    d.new_users = count(s, "SELECT count(*) FROM users WHERE created_at>=$1", since).await?;
    d.listeners = count(s, "SELECT count(DISTINCT user_id) FROM usage_events WHERE kind='stream' AND created_at>=$1", since).await?;
    d.streams = count(s, "SELECT count(*) FROM usage_events WHERE kind='stream' AND created_at>=$1", since).await?;
    d.downloads = count(s, "SELECT count(*) FROM usage_events WHERE kind='download' AND created_at>=$1", since).await?;
    d.failed_jobs = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM source_jobs WHERE state='failed'").fetch_one(&s.db).await?;
    d.critical = count(s, "SELECT count(*) FROM admin_notifications WHERE severity='critical' AND created_at>=$1", since).await?;
    d.warnings = count(s, "SELECT count(*) FROM admin_notifications WHERE severity='warning' AND created_at>=$1", since).await?;
    d.covers_to_review = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pack_web_covers WHERE state='review'").fetch_one(&s.db).await?;
    d.drafts = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM featured_collections WHERE status='draft'").fetch_one(&s.db).await?;
    let rows = sqlx::query("SELECT field,value FROM metadata_overrides WHERE updated_by=$1 AND updated_at>=$2 LIMIT 20000")
        .bind(crate::ai_jobs::AUTO_AI)
        .bind(since)
        .fetch_all(&s.db)
        .await?;
    let mut by: HashMap<String, i64> = HashMap::new();
    for r in rows {
        let found = serde_json::from_str::<Value>(&r.get::<String, _>("value")).ok().is_some_and(|v| v["state"] == "found");
        if found {
            *by.entry(r.get("field")).or_default() += 1;
        }
    }
    let mut ai: Vec<_> = by.into_iter().collect();
    ai.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    d.ai = ai;
    d.ai_calls = crate::ai_router::calls_today(s).await?;
    d.ai_limit = crate::admin_modules::setting(s, "ai").await["dailyLimit"].as_i64().unwrap_or(500);
    Ok(d)
}

/// Send the summary now; false when no Discord webhook is set.
pub(crate) async fn send_digest(s: &AppState) -> Result<bool> {
    let Some((url, _)) = crate::admin_modules::discord_webhook(s).await else {
        return Ok(false);
    };
    let text = digest_text(&collect_digest(s).await?);
    crate::admin_modules::send_discord(s, url, text).await.map_err(|e| anyhow::anyhow!("{}", e.2))?;
    Ok(true)
}

/// `POST /v1/admin/ai/digest`: send today's summary to Discord now.
pub async fn digest_now(State(s): State<AppState>, _: Staff<perm::SettingsWrite>) -> ApiResult<Json<Value>> {
    match send_digest(&s).await {
        Ok(true) => Ok(Json(json!({ "sent": true }))),
        Ok(false) => Err(ApiError(StatusCode::CONFLICT, "DISCORD_NOT_SET", "Connect Discord in Settings first".into())),
        Err(e) => Err(ApiError(StatusCode::BAD_GATEWAY, "DIGEST_FAILED", e.to_string())),
    }
}

// ------------------------------------------------------------ scheduler

async fn tick(s: &AppState) -> Result<()> {
    let local = local_now();
    let settings = crate::admin_modules::setting(s, "ai").await;
    if local.hour() >= DIGEST_HOUR && settings["digest"].as_bool() != Some(false) {
        let key = format!("digest:{}", local.format("%Y-%m-%d"));
        if claim(s, &key).await? {
            match send_digest(s).await {
                Ok(true) => {}
                Ok(false) => release(s, &key).await,
                Err(error) => {
                    release(s, &key).await;
                    return Err(error);
                }
            }
        }
    }
    if local.hour() >= COLLECTION_HOUR {
        let week = local.iso_week();
        let key = format!("collection:{}-W{:02}", week.year(), week.week());
        if let Some((ai_key, model)) = task_ready(s, "collections").await? {
            if claim(s, &key).await? {
                match draft_collection(s, &ai_key, &model, crate::ai_jobs::AUTO_AI).await {
                    Ok(Some(_)) => {}
                    Ok(None) => {}
                    Err(error) => {
                        release(s, &key).await;
                        return Err(error);
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn start(s: AppState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            if let Err(error) = tick(&s).await {
                tracing::warn!(%error, "AI studio schedule deferred");
                tokio::time::sleep(std::time::Duration::from_secs(3300)).await;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collection_draft_is_checked() {
        let ok = r#"{"title":"Afro House กลองอุ่นๆ","description":"ชุดกลองและเพอร์คัชชันแนว Afro House จังหวะ 122 BPM","items":[0,1,2,3,4,5,6,7,7,99],"confidence":0.8}"#;
        let d = parse_draft(ok, 20).unwrap();
        assert_eq!(d.items, vec![0, 1, 2, 3, 4, 5, 6, 7], "no repeats, nothing outside the list");
        assert_eq!(d.title, "Afro House กลองอุ่นๆ");
        assert!(parse_draft(r#"{"title":"x","items":[0,1,2],"confidence":0.9}"#, 20).is_none(), "too few sounds");
        assert!(parse_draft(r#"{"title":"x","items":[0,1,2,3,4,5,6,7],"confidence":0.3}"#, 20).is_none(), "not sure");
        assert!(parse_draft(r#"{"title":"ดู http://x","items":[0,1,2,3,4,5,6,7],"confidence":0.9}"#, 20).is_none(), "no links");
    }

    #[test]
    fn the_digest_says_what_needs_doing() {
        let quiet = Digest { date: "8/12/2026".into(), ai_limit: 500, ..Digest::default() };
        let text = digest_text(&quiet);
        assert!(text.contains("8/12/2026") && text.contains("ไม่มีเรื่องที่ต้องจัดการ") && text.contains("ยังไม่มีผลใหม่"));
        let busy = Digest { failed_jobs: 2, covers_to_review: 3, drafts: 1, warnings: 1, ai: vec![("aiThai".into(), 4)], ai_calls: 40, ai_limit: 500, ..quiet };
        let text = digest_text(&busy);
        assert!(text.contains("งานล้มเหลว 2") && text.contains("ปกรอตรวจ 3") && text.contains("คอลเลกชันรอเผยแพร่ 1") && text.contains("แปลไทย 4") && text.contains("40/500"));
    }
}
