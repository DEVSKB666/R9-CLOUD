//! The owner's AI router (9router on the same host), an OpenAI-compatible API.
//! Used to name a pack's genre when its title does not say it. The key is sealed
//! on disk like the Serper key and never leaves the server; the model is chosen
//! in Admin from the list the router reports.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::{Context, Result};
use axum::{extract::State, http::StatusCode, Json};
use r9_cloud_library::sound_types::genre_names;
use serde::Deserialize;
use serde_json::{json, Value};

/// The AI must be at least this sure, else the pack waits for the owner.
const MIN_CONFIDENCE: f64 = 0.6;
/// Genres the AI may give one pack.
const MAX_GENRES: usize = 2;
/// Sound names sent with the title as context.
const SAMPLE_NAMES: i64 = 40;

pub(crate) fn base_url() -> String {
    std::env::var("AI_ROUTER_URL")
        .unwrap_or_else(|_| "http://host.docker.internal:20129/v1".into())
        .trim_end_matches('/')
        .to_owned()
}

fn key_path(s: &AppState) -> std::path::PathBuf {
    s.config.cloud_data_dir.join("ai-router-key.sealed")
}

pub(crate) async fn key(s: &AppState) -> Result<Option<String>> {
    if let Ok(v) = std::env::var("AI_ROUTER_KEY") {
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

/// The model chosen in Admin ("" until one is chosen).
pub(crate) async fn model(s: &AppState) -> Result<String> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM app_settings WHERE key='ai'")
        .fetch_optional(&s.db)
        .await?;
    Ok(raw
        .and_then(|r| serde_json::from_str::<Value>(&r).ok())
        .and_then(|v| v["model"].as_str().map(str::to_owned))
        .unwrap_or_default())
}

/// Key and model, when the AI lookup can run.
pub(crate) async fn ready(s: &AppState) -> Result<Option<(String, String)>> {
    let model = model(s).await?;
    if model.is_empty() {
        return Ok(None);
    }
    Ok(key(s).await?.map(|k| (k, model)))
}

/// The most a text answer may weigh; pictures get more (`crate::ai_web`).
const MAX_ANSWER: usize = 2 * 1024 * 1024;

async fn get_json(s: &AppState, api_key: &str, path: &str, body: Option<Value>, timeout: u64) -> Result<Value> {
    request_json(s, api_key, path, body, timeout, MAX_ANSWER).await
}

async fn request_json(s: &AppState, api_key: &str, path: &str, body: Option<Value>, timeout: u64, max: usize) -> Result<Value> {
    let url = format!("{}{path}", base_url());
    let request = match &body {
        Some(body) => s.http.post(url).json(body),
        None => s.http.get(url),
    };
    let response = request
        .timeout(std::time::Duration::from_secs(timeout))
        .bearer_auth(api_key)
        .send()
        .await?;
    let status = response.status();
    if !status.is_success() {
        // 9router says why in the body ("No active credentials for provider: …"); that is what the log needs.
        let body = crate::sampledrive::bounded_body(response, 16 * 1024).await.unwrap_or_default();
        return Err(Refused { status, said: reason(&body, api_key) }.into());
    }
    let bytes = crate::sampledrive::bounded_body(response, max).await?;
    parse_answer(&bytes)
}

/// 9router answered with an error status.
#[derive(Debug)]
pub(crate) struct Refused {
    pub status: StatusCode,
    pub said: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "9router answered {}: {}", self.status.as_u16(), self.said)
    }
}

impl std::error::Error for Refused {}

/// The reason in an error body, one short line, never with the key in it.
fn reason(body: &[u8], api_key: &str) -> String {
    let text = String::from_utf8_lossy(body);
    let value = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
    let said = value["error"]["message"].as_str().or(value["error"].as_str()).or(value["message"].as_str()).unwrap_or(&text);
    let line = said.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = if api_key.is_empty() { line } else { line.replace(api_key, "***") };
    line.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// A JSON reply, or a streamed one (server-sent events) folded into the same
/// shape: some 9router combos stream even when asked not to.
pub(crate) fn parse_answer(bytes: &[u8]) -> Result<Value> {
    if let Ok(value) = serde_json::from_slice::<Value>(bytes) {
        return Ok(value);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| anyhow::anyhow!(BadAnswer))?;
    let mut content = String::new();
    let mut seen = false;
    for line in text.lines() {
        let Some(data) = line.trim().strip_prefix("data:") else { continue };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else { continue };
        seen = true;
        let choice = &chunk["choices"][0];
        if let Some(part) = choice["delta"]["content"].as_str().or(choice["message"]["content"].as_str()) {
            content.push_str(part);
        }
    }
    if !seen {
        return Err(anyhow::anyhow!(BadAnswer));
    }
    Ok(json!({ "choices": [{ "message": { "role": "assistant", "content": content } }] }))
}

/// 9router answered, but not with something we can read.
#[derive(Debug)]
pub(crate) struct BadAnswer;

impl std::fmt::Display for BadAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("9router answered in a format the server cannot read")
    }
}

impl std::error::Error for BadAnswer {}

/// One of 9router's lists as it answers it: `/models`, `/models/web` or `/models/image`.
pub(crate) async fn list(s: &AppState, api_key: &str, path: &str) -> Result<Value> {
    get_json(s, api_key, path, None, 8).await
}

pub(crate) async fn models(s: &AppState, api_key: &str) -> Result<Vec<String>> {
    let data = get_json(s, api_key, "/models", None, 15).await?;
    let mut ids: Vec<String> = data["data"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| m["id"].as_str().map(str::to_owned))
        .filter(|id| !id.is_empty() && id.len() <= 200)
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// What the AI decided about a pack, already checked against the vocabulary.
#[derive(Debug, PartialEq)]
pub(crate) struct Verdict {
    pub genres: Vec<String>,
    pub reason: String,
}

/// Read the model's reply: JSON (possibly inside a code fence), genres from the
/// vocabulary only, and sure enough. Anything else is "not found".
pub(crate) fn parse_verdict(content: &str) -> Option<Verdict> {
    let start = content.find('{')?;
    let end = content.rfind('}')?;
    let value: Value = serde_json::from_str(content.get(start..=end)?).ok()?;
    let confidence = value["confidence"].as_f64().unwrap_or(0.0);
    if confidence < MIN_CONFIDENCE {
        return None;
    }
    let mut genres: Vec<String> = Vec::new();
    for g in value["genres"].as_array()?.iter().filter_map(Value::as_str) {
        let known = genre_names().find(|n| n.eq_ignore_ascii_case(g.trim()));
        if let Some(known) = known {
            if !genres.iter().any(|x| x == known) && genres.len() < MAX_GENRES {
                genres.push(known.to_owned());
            }
        }
    }
    if genres.is_empty() {
        return None;
    }
    let reason: String = value["reason"].as_str().unwrap_or("").chars().take(300).collect();
    Some(Verdict { genres, reason })
}

/// Ask the model for a pack's genre from its title and some of its sound names.
pub(crate) async fn classify_pack(s: &AppState, api_key: &str, model: &str, pack: &str, title: &str) -> Result<Option<Verdict>> {
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM samples WHERE pack_id=$1 ORDER BY name LIMIT $2")
        .bind(pack)
        .bind(SAMPLE_NAMES)
        .fetch_all(&s.db)
        .await?;
    let vocabulary = genre_names().collect::<Vec<_>>().join(", ");
    let system = format!(
        "You label music sample packs (as sold on Splice, Loopmasters and similar stores) with their musical genre. \
         Use what you know about the pack, its label and its artist, and the sound names. \
         Choose one or two genres ONLY from this list: {vocabulary}. \
         Reply with JSON only: {{\"genres\": [\"...\"], \"confidence\": 0.0-1.0, \"reason\": \"one short sentence\"}}. \
         If you do not know, reply {{\"genres\": [], \"confidence\": 0, \"reason\": \"unknown\"}}."
    );
    let user = format!("Pack title: {title}\nSome sound names:\n{}", names.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n"));
    let content = chat(s, api_key, model, &system, &user, 200).await?;
    Ok(parse_verdict(&content))
}

/// One AI question and its text answer. Every call counts toward the daily limit.
pub(crate) async fn chat(s: &AppState, api_key: &str, model: &str, system: &str, user: &str, max_tokens: u32) -> Result<String> {
    converse(s, api_key, model, system, vec![json!({"role": "user", "content": user})], max_tokens).await
}

/// A conversation and the AI's next answer. Counts as one call.
pub(crate) async fn converse(s: &AppState, api_key: &str, model: &str, system: &str, messages: Vec<Value>, max_tokens: u32) -> Result<String> {
    converse_within(s, api_key, model, system, messages, max_tokens, 45).await
}

/// `converse`, waiting at most `timeout` seconds.
pub(crate) async fn converse_within(s: &AppState, api_key: &str, model: &str, system: &str, messages: Vec<Value>, max_tokens: u32, timeout: u64) -> Result<String> {
    record_call(s).await?;
    let mut all = vec![json!({"role": "system", "content": system})];
    all.extend(messages);
    let body = json!({
        "model": model,
        "stream": false,
        "temperature": 0,
        "max_tokens": max_tokens,
        "messages": all,
    });
    let data = get_json(s, api_key, "/chat/completions", Some(body), timeout).await?;
    // A combo's name says nothing about which of its models answered.
    tracing::debug!(asked = model, answered = data["model"].as_str().unwrap_or_default(), "AI answered");
    answer_text(&data).context("The AI router returned no answer")
}

/// The words of an answer: a text, or the text parts some providers send as a list.
fn answer_text(data: &Value) -> Option<String> {
    let content = &data["choices"][0]["message"]["content"];
    if let Some(text) = content.as_str() {
        return Some(text.to_owned());
    }
    let parts: String = content.as_array()?.iter().filter_map(|p| p["text"].as_str()).collect();
    (!parts.is_empty()).then_some(parts)
}

/// Any other 9router endpoint (web search, page reading, image generation),
/// with the server's key and at most `max` bytes of answer. Counts as one call.
pub(crate) async fn post(s: &AppState, api_key: &str, path: &str, body: Value, timeout: u64, max: usize) -> Result<Value> {
    record_call(s).await?;
    request_json(s, api_key, path, Some(body), timeout, max).await
}

const DAY_MS: i64 = 86_400_000;

/// AI calls made today (UTC).
pub(crate) async fn calls_today(s: &AppState) -> Result<i64> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM app_settings WHERE key='ai.usage'").fetch_optional(&s.db).await?;
    let usage = raw.and_then(|r| serde_json::from_str::<Value>(&r).ok()).unwrap_or(Value::Null);
    let today = crate::routes::now() / DAY_MS;
    Ok(if usage["day"].as_i64() == Some(today) { usage["calls"].as_i64().unwrap_or(0) } else { 0 })
}

async fn record_call(s: &AppState) -> Result<()> {
    let calls = calls_today(s).await? + 1;
    let value = json!({"day": crate::routes::now() / DAY_MS, "calls": calls}).to_string();
    sqlx::query("INSERT INTO app_settings(key,value,updated_by,updated_at) VALUES('ai.usage',$1,'system',$2) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at")
        .bind(value)
        .bind(crate::routes::now())
        .execute(&s.db)
        .await?;
    Ok(())
}

/// Key and model when the AI may do `task` now: the task is switched on in
/// Settings and today's limit is not used up.
pub(crate) async fn task_ready(s: &AppState, task: &str) -> Result<Option<(String, String)>> {
    let settings = crate::admin_modules::setting(s, "ai").await;
    if settings[task].as_bool() == Some(false) {
        return Ok(None);
    }
    let limit = settings["dailyLimit"].as_i64().unwrap_or(500);
    if calls_today(s).await? >= limit {
        return Ok(None);
    }
    ready(s).await
}

pub(crate) fn router_error(error: anyhow::Error) -> ApiError {
    let status = error.downcast_ref::<Refused>().map(|r| r.status);
    tracing::warn!(?status, %error, "AI router request failed");
    // Only a failed connection or a timeout means 9router is out of reach.
    let unreachable = error.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_connect() || e.is_timeout());
    if status.is_none() && !unreachable {
        return ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_ROUTER_FAILED", format!("9router answered but the server could not use the answer: {error}"));
    }
    let (code, message) = match status {
        Some(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => ("AI_ROUTER_REJECTED", "9router rejected the key. Create a key in the 9router dashboard and save it again."),
        Some(_) => ("AI_ROUTER_FAILED", "9router could not answer. Check the model is available in 9router."),
        None => ("AI_ROUTER_UNREACHABLE", "The server cannot reach 9router. Check that the ai-relay service is running."),
    };
    ApiError(StatusCode::SERVICE_UNAVAILABLE, code, message.into())
}

/// Admin: whether the AI lookup is set up.
pub async fn status(State(s): State<AppState>, _staff: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let limit = crate::admin_modules::setting(&s, "ai").await["dailyLimit"].as_i64().unwrap_or(500);
    Ok(Json(json!({ "configured": key(&s).await?.is_some(), "model": model(&s).await?, "callsToday": calls_today(&s).await?, "dailyLimit": limit, "chatFeedback": crate::ai_chat::feedback_summary(&s).await })))
}

/// Admin: the models 9router offers, to choose from.
pub async fn list_models(State(s): State<AppState>, _staff: crate::rbac::Staff<crate::rbac::perm::SettingsWrite>) -> ApiResult<Json<Value>> {
    let api_key = key(&s).await?.ok_or_else(|| ApiError::config("9router"))?;
    let models = models(&s, &api_key).await.map_err(router_error)?;
    Ok(Json(json!({ "models": models })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeyInput {
    api_key: String,
}

/// Admin: save (sealed) or remove the 9router key. The key is never returned.
pub async fn set_key(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SettingsWrite>,
    Json(input): Json<KeyInput>,
) -> ApiResult<Json<Value>> {
    let api_key = input.api_key.trim();
    let path = key_path(&s);
    if api_key.is_empty() {
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(anyhow::Error::from(e).into()),
        }
    } else {
        if api_key.len() < 8 || api_key.len() > 512 || api_key.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(ApiError::bad("Enter the API key from the 9router dashboard"));
        }
        // Check it works before keeping it.
        models(&s, api_key).await.map_err(router_error)?;
        crate::cover_search::write_sealed(&s, &path, api_key).await?;
        crate::pack_genre::retry_waiting(&s).await?;
    }
    let mut tx = s.db.begin().await?;
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "ai.router.key",
        "9router",
        json!(null),
        json!({ "configured": !api_key.is_empty() }),
        "Owner changed the AI router key",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "configured": !api_key.is_empty() })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelInput {
    model: String,
}

/// Admin: choose the model, from the router's own list.
pub async fn set_model(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SettingsWrite>,
    Json(input): Json<ModelInput>,
) -> ApiResult<Json<Value>> {
    let api_key = key(&s).await?.ok_or_else(|| ApiError::config("9router"))?;
    let available = models(&s, &api_key).await.map_err(router_error)?;
    if !available.iter().any(|m| *m == input.model) {
        return Err(ApiError::bad("Choose a model 9router offers"));
    }
    let before = model(&s).await?;
    let mut tx = s.db.begin().await?;
    // Keep the task switches and limit stored alongside the model.
    let mut value = crate::admin_modules::setting(&s, "ai").await;
    value["model"] = json!(input.model);
    sqlx::query("INSERT INTO app_settings(key,value,updated_by,updated_at) VALUES('ai',$1,$2,$3) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at")
        .bind(value.to_string())
        .bind(&owner.sub)
        .bind(crate::routes::now())
        .execute(&mut *tx)
        .await?;
    crate::metadata::audit_tx(&mut tx, &owner.sub, "ai.router.model", "9router", json!({ "model": before }), json!({ "model": input.model }), "Owner chose the AI model")
        .await?;
    tx.commit().await?;
    // Packs that waited for a lookup get one now.
    crate::pack_genre::retry_waiting(&s).await?;
    Ok(Json(json!({ "model": input.model })))
}

/// Admin: one real question, to see the chosen model answer.
pub async fn test(State(s): State<AppState>, _staff: crate::rbac::Staff<crate::rbac::perm::SettingsWrite>) -> ApiResult<Json<Value>> {
    let (api_key, model) = ready(&s).await?.ok_or_else(|| ApiError::config("9router"))?;
    let started = std::time::Instant::now();
    let body = json!({
        "model": model, "stream": false, "temperature": 0, "max_tokens": 20,
        "messages": [{"role": "user", "content": "Reply with the single word: ok"}],
    });
    let data = get_json(&s, &api_key, "/chat/completions", Some(body), 45).await.map_err(router_error)?;
    let answer = data["choices"][0]["message"]["content"].as_str().unwrap_or("").trim().chars().take(40).collect::<String>();
    if answer.is_empty() {
        return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_ROUTER_FAILED", "The model returned an empty answer.".into()));
    }
    Ok(Json(json!({ "ok": true, "model": model, "ms": started.elapsed().as_millis() as u64 })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_streamed_answer_reads_like_a_plain_one() {
        let sse = concat!(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"{\\\"genres\\\":\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\" [\\\"House\\\"]}\"}}]}\n\n",
            "data: [DONE]\n"
        );
        let v = parse_answer(sse.as_bytes()).unwrap();
        assert_eq!(v["choices"][0]["message"]["content"], "{\"genres\": [\"House\"]}");
        let plain = parse_answer(br#"{"choices":[{"message":{"content":"ok"}}]}"#).unwrap();
        assert_eq!(plain["choices"][0]["message"]["content"], "ok");
        assert!(parse_answer(b"<html>gateway</html>").is_err());
    }

    #[test]
    fn an_error_says_why_and_never_shows_the_key() {
        assert_eq!(reason(br#"{"error":{"message":"No active credentials for provider: tavily"}}"#, "sk-secret"), "No active credentials for provider: tavily");
        assert_eq!(reason(br#"{"error":"bad key sk-secret"}"#, "sk-secret"), "bad key ***");
        assert_eq!(reason(b"<html>\n gateway </html>", ""), "<html> gateway </html>");
        assert_eq!(reason(&[b'x'; 900], "k").chars().count(), 200);
    }

    #[test]
    fn an_answer_in_parts_reads_like_a_plain_one() {
        let parts = json!({"choices": [{"message": {"content": [{"type": "text", "text": "ก"}, {"type": "text", "text": "ข"}]}}]});
        assert_eq!(answer_text(&parts).as_deref(), Some("กข"));
        assert_eq!(answer_text(&json!({"choices": []})), None);
    }

    #[test]
    fn a_sure_answer_from_the_vocabulary_is_kept() {
        let v = parse_verdict("```json\n{\"genres\":[\"house\",\"Deep House\",\"Techno\"],\"confidence\":0.8,\"reason\":\"Lenno makes house\"}\n```").unwrap();
        assert_eq!(v.genres, ["House", "Deep House"]);
        assert_eq!(v.reason, "Lenno makes house");
    }

    #[test]
    fn unsure_unknown_or_broken_answers_are_not_used() {
        assert_eq!(parse_verdict("{\"genres\":[\"House\"],\"confidence\":0.4}"), None);
        assert_eq!(parse_verdict("{\"genres\":[\"Polka Fusion\"],\"confidence\":0.9}"), None);
        assert_eq!(parse_verdict("{\"genres\":[],\"confidence\":0,\"reason\":\"unknown\"}"), None);
        assert_eq!(parse_verdict("I think it is house music"), None);
        assert_eq!(parse_verdict("{\"genres\": \"House\", \"confidence\": 1}"), None);
    }
}
