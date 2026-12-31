//! Web search, page reading and pictures for the assistant, through the
//! owner's 9router (`/v1/search`, `/v1/web/fetch`, `/v1/images/generations`).
//!
//! The server runs these, not the app: the 9router key never leaves the
//! server. Results are data for the model; the fact check in `ai_skills`
//! treats them like any other skill result, so a claim must still be found
//! in what came back. Every result keeps the page it came from, so the app
//! can show the source.
//!
//! Which provider or model does each job is set in Admin (Settings → AI):
//! `searchModel`, `fetchModel`, `imageModel`, plus `plannerModel` and
//! `verifierModel` for the chat itself. Empty means "use the chat model".
use crate::{
    ai_router::{post, router_error, task_ready},
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{extract::State, http::StatusCode, Json};
use serde::Deserialize;
use serde_json::{json, Value};

/// Results kept from one web search.
const MAX_RESULTS: usize = 8;
/// Characters kept from one page.
const MAX_PAGE: usize = 12_000;
/// Pictures per request.
const MAX_IMAGES: u64 = 2;

/// The model or provider Admin chose for `job`, else the chat model.
pub(crate) async fn model_for(s: &AppState, job: &str, chat_model: &str) -> String {
    let settings = crate::admin_modules::setting(s, "ai").await;
    settings[job].as_str().map(str::trim).filter(|m| !m.is_empty() && m.len() <= 200).map(str::to_owned).unwrap_or_else(|| chat_model.to_owned())
}

fn text(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or_default().chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_owned()
}

/// An http(s) URL with a host, at most 2000 characters; nothing else is fetched.
pub(crate) fn safe_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    let ok = url.len() <= 2000 && !host.is_empty() && !host.contains('@') && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| url.to_owned())
}

/// Search results kept to what the assistant can cite: title, page, snippet.
pub(crate) fn search_results(v: &Value) -> Vec<Value> {
    let list = v["results"].as_array().or_else(|| v["data"]["results"].as_array()).map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(|r| {
            let url = safe_url(r["url"].as_str().or_else(|| r["link"].as_str()).unwrap_or_default())?;
            Some(json!({
                "title": text(&r["title"], 200),
                "url": url,
                "snippet": text(r.get("snippet").or_else(|| r.get("content")).or_else(|| r.get("description")).unwrap_or(&Value::Null), 600),
                "published": text(r.get("published_at").or_else(|| r.get("date")).unwrap_or(&Value::Null), 40),
            }))
        })
        .take(MAX_RESULTS)
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchInput {
    query: String,
    #[serde(default)]
    fresh: bool,
}

/// `POST /v1/ai/web/search`: the web, for the assistant's `web_search` skill.
pub async fn search(State(s): State<AppState>, crate::auth::User(user): crate::auth::User, Json(input): Json<SearchInput>) -> ApiResult<Json<Value>> {
    let query = input.query.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(2..=200).contains(&query.chars().count()) || query.chars().any(char::is_control) {
        return Err(ApiError::bad("Search for 2-200 characters"));
    }
    crate::ai_chat::check_rate(&user.sub, "web")?;
    let (key, chat_model) = task_ready(&s, "chat").await?.ok_or_else(off)?;
    let provider = model_for(&s, "searchModel", &chat_model).await;
    let mut body = json!({ "query": query, "max_results": MAX_RESULTS, "provider": provider });
    if input.fresh {
        body["time_range"] = json!("month");
    }
    let found = post(&s, &key, "/search", body, 30).await.map_err(router_error)?;
    let results = search_results(&found);
    Ok(Json(json!({ "query": query, "results": results, "provider": found["provider"].as_str().unwrap_or_default() })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FetchInput {
    url: String,
}

/// `POST /v1/ai/web/read`: one page as text, for the assistant's `read_page` skill.
pub async fn read(State(s): State<AppState>, crate::auth::User(user): crate::auth::User, Json(input): Json<FetchInput>) -> ApiResult<Json<Value>> {
    let url = safe_url(&input.url).ok_or_else(|| ApiError::bad("Give a web address that starts with https://"))?;
    crate::ai_chat::check_rate(&user.sub, "web")?;
    let (key, chat_model) = task_ready(&s, "chat").await?.ok_or_else(off)?;
    let provider = model_for(&s, "fetchModel", &chat_model).await;
    let page = post(&s, &key, "/web/fetch", json!({ "url": url, "format": "markdown", "max_characters": MAX_PAGE, "provider": provider }), 30).await.map_err(router_error)?;
    let data = if page["data"].is_object() { &page["data"] } else { &page };
    Ok(Json(json!({
        "url": url,
        "title": text(&data["title"], 300),
        "text": text(&data["content"]["text"], MAX_PAGE),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageInput {
    prompt: String,
    #[serde(default)]
    size: Option<String>,
}

const SIZES: &[&str] = &["1024x1024", "1024x1536", "1536x1024"];

/// `POST /v1/ai/image`: a picture the user confirmed, for the `make_image` action.
pub async fn image(State(s): State<AppState>, crate::auth::User(user): crate::auth::User, Json(input): Json<ImageInput>) -> ApiResult<Json<Value>> {
    let prompt = input.prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(3..=1000).contains(&prompt.chars().count()) || prompt.chars().any(char::is_control) {
        return Err(ApiError::bad("Describe the picture in 3-1000 characters"));
    }
    crate::ai_chat::check_rate(&user.sub, "image")?;
    let (key, chat_model) = task_ready(&s, "chat").await?.ok_or_else(off)?;
    let model = model_for(&s, "imageModel", &chat_model).await;
    if model == chat_model {
        return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_IMAGE_OFF", "Pictures are not set up: choose an image model in Admin".into()));
    }
    let size = input.size.as_deref().filter(|z| SIZES.contains(z)).unwrap_or("1024x1024");
    let made = post(&s, &key, "/images/generations", json!({ "model": model, "prompt": prompt, "n": MAX_IMAGES.min(1), "size": size, "response_format": "b64_json" }), 120).await.map_err(router_error)?;
    let images: Vec<Value> = made["data"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|d| {
            if let Some(b64) = d["b64_json"].as_str().filter(|b| b.len() < 12 * 1024 * 1024 && b.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c))) {
                return Some(json!({ "src": format!("data:image/png;base64,{b64}") }));
            }
            d["url"].as_str().filter(|u| u.starts_with("https://")).map(|u| json!({ "src": u }))
        })
        .take(MAX_IMAGES as usize)
        .collect();
    if images.is_empty() {
        return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_ROUTER_FAILED", "The image model made no picture".into()));
    }
    Ok(Json(json!({ "prompt": prompt, "images": images, "model": model })))
}

fn off() -> ApiError {
    ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_CHAT_OFF", "The assistant is not available right now".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_read() {
        assert_eq!(safe_url(" https://en.wikipedia.org/wiki/Camelot_Wheel ").as_deref(), Some("https://en.wikipedia.org/wiki/Camelot_Wheel"));
        for bad in ["file:///etc/passwd", "javascript:alert(1)", "https://", "https://user:pw@host/x", "https://a b/c", "ftp://x"] {
            assert!(safe_url(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn search_results_keep_title_page_and_snippet() {
        let raw = json!({"results": [
            {"title": "Blinding Lights", "url": "https://songbpm.com/x", "snippet": "171 BPM, F minor", "published_at": "2020-01-01"},
            {"title": "no url"},
            {"title": "bad", "url": "javascript:x"}
        ]});
        let r = search_results(&raw);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0]["url"], "https://songbpm.com/x");
        assert_eq!(r[0]["snippet"], "171 BPM, F minor");
        let nested = json!({"data": {"results": [{"title": "t", "link": "https://a.example/b", "content": "c"}]}});
        assert_eq!(search_results(&nested)[0]["snippet"], "c");
    }
}
