//! Web search, page reading and pictures for the assistant, and which model or
//! provider does each of its jobs.
//!
//! The server runs these, not the app: the 9router key never leaves the
//! server. Results are data for the model; the fact check in `ai_skills`
//! treats them like any other skill result, so a claim must still be found in
//! what came back. Every result keeps the page it came from.
//!
//! Admin (Settings → AI) may name the provider or model for a job. Left empty,
//! the server picks from what 9router says it has now, tries the next one when
//! one fails, and falls back to what needs no account at all: Wikipedia's
//! search, and reading the page itself. A provider 9router lists may still not
//! work (some are listed without an account), so one that fails rests a while.
use crate::{
    ai_router::{self, post, router_error, task_ready},
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::{ensure, Context, Result};
use axum::{extract::State, http::StatusCode, Json};
use base64::{engine::general_purpose::STANDARD, Engine};
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

/// Results kept from one web search.
const MAX_RESULTS: usize = 8;
/// Characters kept from one page, and from each page a search reads by itself.
const MAX_PAGE: usize = 12_000;
const PAGE_PART: usize = 4_000;
/// Wordings of one question searched at the same time, and pages read for it.
const MAX_QUERIES: usize = 4;
const MAX_READ: usize = 3;
/// A page with less text than this was not really read (a wall or an empty shell).
const THIN_PAGE: usize = 400;
/// What a page may weigh before it is read.
const MAX_HTML: usize = 3 * 1024 * 1024;
/// A picture as it arrives, in base64, and as the app gets it.
const MAX_PICTURE_ANSWER: usize = 28 * 1024 * 1024;
const MAX_PICTURE: usize = 8 * 1024 * 1024;
/// Cloudflare ends a request after 100 seconds.
const PICTURE_SECONDS: u64 = 90;
/// Per user and day, on top of the shared daily limit.
const PICTURES_A_DAY: i64 = 20;
const LOOKUPS_A_DAY: i64 = 300;
/// How the server names itself to the pages it reads.
const READER: &str = "Mozilla/5.0 (compatible; assistant-reader/1.0)";
/// In Admin: this job is switched off.
pub(crate) const OFF: &str = "none";

// ------------------------------------------------------ what 9router offers

/// What 9router offers now, per job.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Offers {
    /// Chat models.
    pub chat: Vec<String>,
    /// Names `/v1/search` takes as its provider.
    pub search: Vec<String>,
    /// Names `/v1/web/fetch` takes as its provider.
    pub fetch: Vec<String>,
    /// Picture models.
    pub image: Vec<String>,
}

fn entries(list: &Value) -> impl Iterator<Item = (&str, &str)> {
    list["data"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|m| Some((m["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 200)?, m["kind"].as_str().unwrap_or_default())))
}

/// 9router's three lists as offers. Its web list names a provider
/// `<alias>/search` or `<alias>/fetch`; the calls take the alias alone.
fn read_offers(models: &Value, web: &Value, image: &Value) -> Offers {
    let of_kind = |kind: &str, tail: &str| -> Vec<String> { entries(web).filter(|(_, k)| *k == kind).map(|(id, _)| id.strip_suffix(tail).unwrap_or(id).to_owned()).collect() };
    Offers {
        chat: entries(models).map(|(id, _)| id.to_owned()).collect(),
        search: of_kind("webSearch", "/search"),
        fetch: of_kind("webFetch", "/fetch"),
        image: entries(image).map(|(id, _)| id.to_owned()).collect(),
    }
}

struct Held {
    base: String,
    until: Instant,
    offers: Offers,
}

/// What 9router offers, asked again every ten minutes (every minute while it does not answer).
pub(crate) async fn offers(s: &AppState, key: &str) -> Offers {
    static HELD: OnceLock<tokio::sync::Mutex<Option<Held>>> = OnceLock::new();
    let mut held = HELD.get_or_init(Default::default).lock().await;
    let base = ai_router::base_url();
    if let Some(h) = held.as_ref() {
        if h.base == base && Instant::now() < h.until {
            return h.offers.clone();
        }
    }
    let (models, web, image) = tokio::join!(ai_router::list(s, key, "/models"), ai_router::list(s, key, "/models/web"), ai_router::list(s, key, "/models/image"));
    let answered = models.is_ok();
    let list = |r: Result<Value>| r.unwrap_or(Value::Null);
    let mut next = read_offers(&list(models), &list(web), &list(image));
    if !answered {
        // Out of reach for a moment: what it offered before is the better guess.
        if let Some(h) = held.as_ref().filter(|h| h.base == base) {
            next = h.offers.clone();
        }
    }
    let wait = Duration::from_secs(if answered { 600 } else { 60 });
    *held = Some(Held { base, until: Instant::now() + wait, offers: next.clone() });
    next
}

// --------------------------------------------------------- who does which job

/// Web search services, the ones with the best results for facts first.
const SEARCH_ORDER: &[&str] = &["tavily", "exa", "serper", "brave-search", "brave", "google-pse", "linkup", "searchapi", "youcom", "jina-reader", "tinyfish", "ollama-search", "ollama", "glm"];
/// Chat providers 9router can search the web with (they answer from pages and
/// name them), by the alias their model ids start with.
const CHAT_SEARCH: &[(&str, &str)] = &[
    ("gemini", "gemini"),
    ("ag", "antigravity"),
    ("perplexity", "perplexity"),
    ("pplx", "perplexity"),
    ("perplexity-agent", "perplexity-agent"),
    ("pa", "perplexity-agent"),
    ("openai", "openai"),
    ("xai", "xai"),
    ("kimi", "kimi"),
    ("minimax", "minimax"),
    ("vercel-ai-gateway", "vercel-ai-gateway"),
    ("vercel", "vercel-ai-gateway"),
];
const FETCH_ORDER: &[&str] = &["firecrawl", "jina-reader", "tavily", "exa", "tinyfish", "ollama"];
/// Picture models by what their ids say, the ones that follow a description best first.
const PICTURE_ORDER: &[&str] = &["gpt-image", "nano-banana", "pro-image", "flash-image", "image-preview", "imagen", "seedream", "flux", "image"];
/// Models that can weigh what was found and write it up, by maker and size, the best first.
const THINKERS: &[(&str, &str)] = &[("claude", "sonnet"), ("gpt", ""), ("gemini", "pro"), ("claude", "opus")];
/// Quick models that can read an answer against its sources.
const CHECKERS: &[(&str, &str)] = &[("gemini", "flash"), ("claude", "haiku"), ("gpt", ""), ("claude", "sonnet"), ("gpt", "mini"), ("grok", "")];
/// What the names of a maker's smaller models hold, and of those made for one kind of work.
const SMALL: &[&str] = &["mini", "nano", "lite", "flash", "small", "oss", "turbo", "base", "free", "codex", "review", "agentic", "composer"];
/// Models that do something else than answer in words, and variants of one listed anyway.
const NOT_CHAT: &[&str] = &["image", "tts", "audio", "live", "embed", "transcribe", "robotics", "computer-use", "["];

fn push_new(out: &mut Vec<String>, name: &str) {
    if !name.is_empty() && !out.iter().any(|x| x == name) {
        out.push(name.to_owned());
    }
}

/// `have`, in the order of `best`, then the rest as they came.
fn by_order(have: &[String], best: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for name in best {
        if let Some(found) = have.iter().find(|h| h.as_str() == *name) {
            push_new(&mut out, found);
        }
    }
    for name in have {
        push_new(&mut out, name);
    }
    out
}

/// Who to ask to search the web, in turn: Admin's choice, search services with
/// an account, chat providers that search, then the ones that need no account.
fn search_chain(chosen: &str, offers: &Offers) -> Vec<String> {
    let mut out = Vec::new();
    push_new(&mut out, chosen);
    let ordered = by_order(&offers.search, SEARCH_ORDER);
    ordered.iter().filter(|p| *p != "searxng").for_each(|p| push_new(&mut out, p));
    for (alias, provider) in CHAT_SEARCH {
        if offers.chat.iter().any(|m| m.split('/').next() == Some(*alias) && m.contains('/')) {
            push_new(&mut out, provider);
        }
    }
    ordered.iter().filter(|p| *p == "searxng").for_each(|p| push_new(&mut out, p));
    out
}

/// Picture models in turn: Admin's choice alone, else all 9router lists, the
/// ones that follow a description best first.
fn picture_chain(chosen: &str, offers: &Offers) -> Vec<String> {
    if chosen == OFF {
        return Vec::new();
    }
    if !chosen.is_empty() {
        return vec![chosen.to_owned()];
    }
    let mut out = Vec::new();
    for part in PICTURE_ORDER {
        offers.image.iter().filter(|m| m.to_lowercase().contains(part)).for_each(|m| push_new(&mut out, m));
    }
    offers.image.iter().for_each(|m| push_new(&mut out, m));
    out
}

fn family(model: &str) -> &'static str {
    let model = model.to_lowercase();
    ["gemini", "claude", "gpt", "grok", "deepseek", "qwen", "kimi", "glm"].into_iter().find(|f| model.contains(f)).unwrap_or("")
}

/// Who may read an answer against its sources, in turn: Admin's choice alone,
/// else quick models of another family than the one that wrote it.
fn checker_chain(chosen: &str, writer: &str, offers: &Offers) -> Vec<String> {
    if chosen == OFF {
        return Vec::new();
    }
    if !chosen.is_empty() {
        return if chosen == writer { Vec::new() } else { vec![chosen.to_owned()] };
    }
    let own = family(writer);
    let mut out = best_of(CHECKERS.iter().filter(|(maker, _)| *maker != own), offers);
    out.retain(|m| m != writer);
    out
}

/// Who may write the answers, in turn: Admin's choice, else the best models of
/// the accounts connected; then the main model, which is known to answer.
fn thinker_chain(chosen: &str, main: &str, offers: &Offers) -> Vec<String> {
    let mut out = Vec::new();
    push_new(&mut out, chosen);
    if chosen.is_empty() {
        out = best_of(THINKERS.iter(), offers);
        out.retain(|m| direct(m));
    }
    push_new(&mut out, main);
    out
}

/// Whether a model comes from the maker's own account, not from a service that
/// resells everyone's models ("openrouter/google/gemini…") and lists hundreds
/// of them whether or not there is any credit.
fn direct(model: &str) -> bool {
    model.matches('/').count() < 2
}

/// The newest models of these makers and sizes, one per provider, those of
/// the makers' own accounts before all others.
fn best_of<'a>(kinds: impl Iterator<Item = &'a (&'a str, &'a str)>, offers: &Offers) -> Vec<String> {
    let found: Vec<String> = kinds.flat_map(|(maker, size)| newest_of(maker, size, offers)).collect();
    let mut out = Vec::new();
    found.iter().filter(|m| direct(m)).for_each(|m| push_new(&mut out, m));
    found.iter().for_each(|m| push_new(&mut out, m));
    out
}

/// The version in a model's name: "claude-sonnet-5-6" is 5.6, "gpt-4o-2024-08-06"
/// is 4, and "gemini-flash-latest" is always the newest.
fn version(name: &str) -> (u32, u32) {
    if name.contains("latest") {
        return (99, 0);
    }
    let digits = |from: &str| from.chars().take_while(char::is_ascii_digit).collect::<String>();
    // A longer number is a date or a size.
    let number = |d: &str| if d.len() <= 2 { d.parse::<u32>().unwrap_or(0) } else { 0 };
    let Some(at) = name.find(|c: char| c.is_ascii_digit()) else { return (0, 0) };
    let major = digits(&name[at..]);
    let minor = name[at + major.len()..].strip_prefix(['.', '-']).map(digits).unwrap_or_default();
    (number(&major), number(&minor))
}

/// The newest chat model of a maker and size ("" for its full-size ones), from
/// each provider that has one.
fn newest_of(maker: &str, size: &str, offers: &Offers) -> Vec<String> {
    let name = |m: &str| m.rsplit('/').next().unwrap_or(m).to_lowercase();
    let mut found: Vec<&String> = offers
        .chat
        .iter()
        .filter(|m| {
            let name = name(m);
            let fits = if size.is_empty() { !SMALL.iter().any(|x| name.contains(x)) } else { name.contains(size) };
            fits && name.contains(maker) && !NOT_CHAT.iter().any(|x| name.contains(x))
        })
        .collect();
    found.sort_by_key(|m| std::cmp::Reverse(version(&name(m))));
    let mut providers: Vec<&str> = Vec::new();
    found
        .into_iter()
        .filter(|m| {
            let provider = m.split('/').next().unwrap_or_default();
            let first = !providers.contains(&provider);
            providers.push(provider);
            first
        })
        .cloned()
        .collect()
}

/// What Admin wrote for `job`: a model or provider, `none` for a job that can
/// be left out, or "" for "choose for me".
pub(crate) fn chosen(settings: &Value, job: &str) -> String {
    let wrote = settings[job].as_str().map(str::trim).filter(|m| m.len() <= 200).unwrap_or_default();
    if wrote == OFF && !["verifierModel", "imageModel"].contains(&job) { String::new() } else { wrote.to_owned() }
}

/// Providers and models that failed a moment ago: skipped, so that one that is
/// down or out of quota does not slow every answer.
fn resting() -> &'static Mutex<HashMap<String, Rest>> {
    static R: OnceLock<Mutex<HashMap<String, Rest>>> = OnceLock::new();
    R.get_or_init(Default::default)
}
struct Rest {
    until: Instant,
    /// How many times in a row it failed on being tried again.
    strikes: u32,
}
/// What keeps failing is tried again less and less often, but still a few times a day.
const LONGEST_REST: Duration = Duration::from_secs(2 * 3600);

/// How long something that failed is left alone, and whether its provider's
/// other models are too: no account, no credit or no right to the job is the
/// account's trouble, not the model's.
fn rest_after(error: &anyhow::Error) -> (Duration, bool) {
    let minutes = |n: u64| Duration::from_secs(n * 60);
    let Some(refused) = error.downcast_ref::<ai_router::Refused>() else { return (minutes(5), false) };
    let said = refused.said.to_lowercase();
    // What the model's own provider answered is in the text: "[gemini/x] [402]: …".
    let is = |code: u16| refused.status.as_u16() == code || said.contains(&format!("[{code}]"));
    if is(401) || is(402) || is(403) || said.contains("no active credentials") || said.contains("insufficient") {
        (minutes(60), true)
    } else if is(404) || said.contains("not supported") || said.contains("not_supported") {
        (minutes(60), false)
    } else if is(429) {
        (minutes(15), false)
    } else {
        (minutes(5), false)
    }
}
fn rest(job: &str, name: &str, error: &anyhow::Error) {
    let (time, whole_provider) = rest_after(error);
    let now = Instant::now();
    let mut held = resting().lock().unwrap_or_else(|e| e.into_inner());
    let mut lay_down = |key: String| {
        let before = held.get(&key);
        // Several questions asked at once fail at once: that is one failure.
        if before.is_some_and(|r| now < r.until) {
            return;
        }
        let strikes = before.map_or(0, |r| r.strikes) + 1;
        let time = (time * 2u32.pow(strikes.min(8) - 1)).min(LONGEST_REST);
        held.insert(key, Rest { until: now + time, strikes });
    };
    lay_down(format!("{job} {name}"));
    if let Some((provider, _)) = name.split_once('/').filter(|_| whole_provider) {
        lay_down(format!("{job} {provider}/"));
    }
}
/// It did the job: what it failed at before is forgotten.
pub(crate) fn worked(job: &str, name: &str) {
    let mut held = resting().lock().unwrap_or_else(|e| e.into_inner());
    held.remove(&format!("{job} {name}"));
    if let Some((provider, _)) = name.split_once('/') {
        held.remove(&format!("{job} {provider}/"));
    }
}
fn rests(job: &str, name: &str) -> bool {
    let held = resting().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let down = |key: String| held.get(&key).is_some_and(|r| now < r.until);
    down(format!("{job} {name}")) || name.split_once('/').is_some_and(|(provider, _)| down(format!("{job} {provider}/")))
}
/// `chain` without the ones resting; all of it when every one is.
fn awake(job: &str, chain: Vec<String>) -> Vec<String> {
    let up: Vec<String> = chain.iter().filter(|name| !rests(job, name)).cloned().collect();
    if up.is_empty() { chain } else { up }
}

/// Models to read an answer against its sources, in the order to ask them.
pub(crate) async fn checkers(s: &AppState, key: &str, settings: &Value, writer: &str) -> Vec<String> {
    let chosen = chosen(settings, "verifierModel");
    let offers = if chosen.is_empty() { offers(s, key).await } else { Offers::default() };
    checker_chain(&chosen, writer, &offers).into_iter().filter(|m| !rests("check", m)).collect()
}
/// Models to plan and write answers with, in the order to ask them; never empty.
pub(crate) async fn thinkers(s: &AppState, key: &str, settings: &Value, main: &str) -> Vec<String> {
    let chosen = chosen(settings, "answerModel");
    let offers = if chosen.is_empty() { offers(s, key).await } else { Offers::default() };
    awake("answer", thinker_chain(&chosen, main, &offers))
}
/// The model could not do this job ("answer" or "check"): others are asked for a while.
pub(crate) fn failed(job: &str, model: &str, error: &anyhow::Error) {
    rest(job, model, error);
}

/// Whether a picture could be made now. The app's status waits on this, so not for long.
pub(crate) async fn pictures_ready(s: &AppState, settings: &Value) -> bool {
    let chosen = chosen(settings, "imageModel");
    if settings["images"] == false || chosen == OFF {
        return false;
    }
    if !chosen.is_empty() {
        return true;
    }
    let Ok(Some(key)) = ai_router::key(s).await else { return false };
    tokio::time::timeout(Duration::from_secs(3), offers(s, &key)).await.is_ok_and(|o| picture_chain("", &o).iter().any(|m| !rests("image", m)))
}

/// For Admin: what 9router offers per job, and who does each now.
pub(crate) async fn jobs(s: &AppState, key: &str, chat_model: &str) -> Value {
    let settings = crate::admin_modules::setting(s, "ai").await;
    let offers = offers(s, key).await;
    let search = awake("search", search_chain(&chosen(&settings, "searchModel"), &offers));
    let writer = awake("answer", thinker_chain(&chosen(&settings, "answerModel"), chat_model, &offers)).into_iter().next().unwrap_or_default();
    let planner = Some(chosen(&settings, "plannerModel")).filter(|m| !m.is_empty()).unwrap_or_else(|| writer.clone());
    json!({
        "offers": {
            "search": search_chain("", &offers),
            "fetch": by_order(&offers.fetch, FETCH_ORDER),
            "image": offers.image,
        },
        "using": {
            "answerModel": writer,
            "plannerModel": planner,
            "verifierModel": checker_chain(&chosen(&settings, "verifierModel"), &writer, &offers).into_iter().find(|m| !rests("check", m)),
            "searchModel": search.first().map(String::as_str).unwrap_or("wikipedia"),
            "fetchModel": Some(chosen(&settings, "fetchModel")).filter(|m| !m.is_empty()).unwrap_or_else(|| "direct".into()),
            "imageModel": awake("image", picture_chain(&chosen(&settings, "imageModel"), &offers)).first(),
        },
    })
}

// ---------------------------------------------------------------- searching

fn text(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or_default().chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_owned()
}

/// A public web address, at most 2000 characters: no credentials, no odd
/// ports, nothing on this network. What it resolves to is checked again when
/// the page is fetched.
pub(crate) fn safe_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 2000 || raw.chars().any(char::is_whitespace) {
        return None;
    }
    let url = crate::sampledrive::safe_url(raw).ok()?;
    let host = url.host_str()?;
    (!host.ends_with(".internal")).then(|| url.to_string())
}

/// Search results kept to what the assistant can cite: title, page, snippet.
pub(crate) fn search_results(v: &Value) -> Vec<Value> {
    let list = v["results"].as_array().or_else(|| v["data"]["results"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let mut seen: Vec<String> = Vec::new();
    list.iter()
        .filter_map(|r| {
            let url = safe_url(r["url"].as_str().or_else(|| r["link"].as_str()).unwrap_or_default())?;
            if seen.contains(&url) {
                return None;
            }
            seen.push(url.clone());
            // Some answer with an empty snippet and the words in `content`.
            let words = ["snippet", "content", "description"].iter().map(|k| text(&r[*k], 700)).find(|t| !t.is_empty()).unwrap_or_default();
            Some(json!({
                "title": text(&r["title"], 200),
                "url": url,
                "snippet": words,
                "published": text(r.get("published_at").or_else(|| r.get("date")).unwrap_or(&Value::Null), 40),
            }))
        })
        .take(MAX_RESULTS)
        .collect()
}

/// The words a provider is searched with. A chat provider decides itself
/// whether to search: asked a bare question it knows something about, it
/// answers from memory and there is no page to show.
fn search_words(provider: &str, query: &str) -> String {
    if CHAT_SEARCH.iter().any(|(_, p)| *p == provider) {
        format!("Search the web and answer only from the pages you find, citing them: {query}")
    } else {
        query.to_owned()
    }
}

/// What a search found and who searched.
pub(crate) struct Found {
    pub by: String,
    pub results: Vec<Value>,
    /// What a searching model wrote from those pages, when one did the search.
    pub summary: String,
}

/// Search the web, one provider after another until one finds something.
pub(crate) async fn search_web(s: &AppState, key: &str, query: &str, fresh: bool) -> Found {
    let settings = crate::admin_modules::setting(s, "ai").await;
    let chain = awake("search", search_chain(&chosen(&settings, "searchModel"), &offers(s, key).await));
    let started = Instant::now();
    for provider in chain {
        // Enough for two slow ones, then the search that always answers.
        if started.elapsed() > Duration::from_secs(28) {
            break;
        }
        let mut body = json!({ "query": search_words(&provider, query), "max_results": MAX_RESULTS, "provider": provider });
        if fresh {
            body["time_range"] = json!("month");
        }
        match post(s, key, "/search", body, 16, 2 * 1024 * 1024).await {
            Ok(found) => {
                let results = search_results(&found);
                if !results.is_empty() {
                    worked("search", &provider);
                    let summary = text(&found["answer"]["text"], 1500);
                    return Found { by: provider, results: real_pages(results).await, summary };
                }
            }
            Err(error) => {
                tracing::warn!(%provider, %error, "web search provider failed; trying the next one");
                rest("search", &provider, &error);
            }
        }
    }
    Found { by: "wikipedia".into(), results: wikipedia(s, query).await, summary: String::new() }
}

/// Search with every wording at once, put the best pages first and read the
/// first few in full: what a careful person would do before answering.
pub(crate) async fn look_up(s: &AppState, key: &str, queries: &[String], read: usize, fresh: bool) -> Found {
    let started = Instant::now();
    let all = futures_util::future::join_all(queries.iter().map(|q| search_web(s, key, q, fresh))).await;
    let mut results = ranked(&all.iter().map(|f| f.results.as_slice()).collect::<Vec<_>>());
    let mut by: Vec<String> = Vec::new();
    all.iter().filter(|f| !f.results.is_empty()).for_each(|f| push_new(&mut by, &f.by));
    let summary = all.iter().map(|f| f.summary.as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n").chars().take(2_500).collect();

    let to_read: Vec<(usize, String)> = results.iter().enumerate().filter_map(|(at, r)| Some((at, r["url"].as_str().filter(|u| has_words(u))?.to_owned()))).collect();
    let (mut next, mut got) = (0, 0);
    // A second go makes up for pages that would not open, when there is time for one.
    for _ in 0..2 {
        let batch = &to_read[next.min(to_read.len())..(next + read - got).min(to_read.len())];
        if batch.is_empty() || started.elapsed() > Duration::from_secs(55) {
            break;
        }
        next += batch.len();
        let pages = futures_util::future::join_all(batch.iter().map(|(_, url)| tokio::time::timeout(Duration::from_secs(22), read_page(s, key, url)))).await;
        for ((at, _), page) in batch.iter().zip(pages) {
            let Ok(Ok(page)) = page else { continue };
            got += 1;
            results[*at]["text"] = json!(best_parts(&page.text, queries, PAGE_PART));
            if results[*at]["title"] == "" {
                results[*at]["title"] = json!(page.title);
            }
        }
    }
    Found { by: by.join(", "), results, summary }
}

/// Several searches as one list: a page more of them found, and nearer the
/// top, comes first.
fn ranked(lists: &[&[Value]]) -> Vec<Value> {
    let mut scored: Vec<(f64, Value)> = Vec::new();
    for list in lists {
        for (at, r) in list.iter().enumerate() {
            let score = 1.0 / (at as f64 + 2.0);
            match scored.iter_mut().find(|(_, x)| x["url"] == r["url"]) {
                Some((sum, _)) => *sum += score,
                None => scored.push((score, r.clone())),
            }
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().map(|(_, r)| r).take(MAX_RESULTS + 2).collect()
}

/// Whether a page has words of its own; video and social pages show a plain reader nothing.
fn has_words(url: &str) -> bool {
    let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
    !["youtube.com", "youtu.be", "facebook.com", "instagram.com", "tiktok.com", "x.com", "twitter.com", "pinterest.com", "spotify.com"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

/// The parts of a page that speak about what was searched, in their order,
/// after how it begins: the answer is rarely in a long page's first lines.
pub(crate) fn best_parts(text: &str, queries: &[String], max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut words: Vec<String> = queries.iter().flat_map(|q| q.split_whitespace()).map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|w| w.chars().count() >= 3).collect();
    words.sort();
    words.dedup();
    // Pieces of a readable size; one line may hold a whole page.
    let pieces: Vec<String> = text.lines().flat_map(|l| l.chars().collect::<Vec<_>>().chunks(500).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>()).collect();
    let score = |piece: &str| {
        let low = piece.to_lowercase();
        words.iter().filter(|w| low.contains(w.as_str())).count()
    };
    let mut order: Vec<(usize, usize)> = pieces.iter().enumerate().map(|(at, p)| (score(p), at)).collect();
    order.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut keep = vec![false; pieces.len()];
    let mut left = max;
    let mut take = |at: usize, limit: usize| {
        if let Some(piece) = pieces.get(at).filter(|_| !keep[at]) {
            let size = piece.chars().count() + 1;
            if size <= left && max - left < limit {
                keep[at] = true;
                left -= size;
            }
        }
    };
    for at in 0..pieces.len().min(12) {
        take(at, max / 5);
    }
    for (score, at) in order {
        // What follows a label is often its value: "Key", then "F minor".
        if score > 0 {
            take(at, max);
            take(at + 1, max);
        }
    }
    for at in 0..pieces.len() {
        take(at, max);
    }
    let mut out = String::new();
    let mut last: Option<usize> = None;
    for (at, piece) in pieces.iter().enumerate().filter(|(at, _)| keep[*at]) {
        if last.is_some_and(|l| l + 1 != at) {
            out.push_str("…\n");
        }
        out.push_str(piece);
        out.push('\n');
        last = Some(at);
    }
    out.trim_end().to_owned()
}

/// Google's searching models name pages by a redirect link: replace those with
/// the page they lead to, so the source shown is the real one.
async fn real_pages(results: Vec<Value>) -> Vec<Value> {
    let pages = results.into_iter().map(|mut r| async move {
        let url = r["url"].as_str().unwrap_or_default().to_owned();
        if url.starts_with("https://vertexaisearch.cloud.google.com/") {
            if let Ok(Some(real)) = tokio::time::timeout(Duration::from_secs(5), leads_to(&url)).await {
                r["url"] = json!(real);
            }
        }
        r
    });
    let mut seen: Vec<String> = Vec::new();
    futures_util::future::join_all(pages)
        .await
        .into_iter()
        .filter(|r| {
            let url = r["url"].as_str().unwrap_or_default().to_owned();
            let new = !seen.contains(&url);
            seen.push(url);
            new
        })
        .collect()
}

async fn leads_to(url: &str) -> Option<String> {
    let url = crate::sampledrive::safe_url(url).ok()?;
    let reply = crate::sampledrive::public_get(&url, Arc::new(reqwest::cookie::Jar::default())).await.ok()?;
    safe_url(reply.headers().get("location")?.to_str().ok()?)
}

/// Wikipedia's own search, in Thai first for a Thai question. Free, no account.
async fn wikipedia(s: &AppState, query: &str) -> Vec<Value> {
    // Tests stay off the network.
    if cfg!(test) {
        return Vec::new();
    }
    let thai = query.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
    let mut out = Vec::new();
    for lang in if thai { ["th", "en"] } else { ["en", "th"] } {
        let reply = s
            .http
            .get(format!("https://{lang}.wikipedia.org/w/api.php"))
            .query(&[("action", "query"), ("list", "search"), ("format", "json"), ("utf8", "1"), ("srlimit", "6"), ("srsearch", query)])
            .header("user-agent", READER)
            .timeout(Duration::from_secs(8))
            .send()
            .await;
        let Ok(reply) = reply else { continue };
        let Ok(bytes) = crate::sampledrive::bounded_body(reply, 512 * 1024).await else { continue };
        out.extend(wiki_results(lang, &serde_json::from_slice(&bytes).unwrap_or(Value::Null)).into_iter().filter(|r| titled_for(query, r["title"].as_str().unwrap_or_default())));
        if out.len() >= 4 {
            break;
        }
    }
    out.truncate(MAX_RESULTS);
    out
}

/// Whether a title shares a word with what was searched. Wikipedia answers
/// every search with some page that has the words somewhere: "Dry suit" for
/// how to get a tight sub bass.
fn titled_for(query: &str, title: &str) -> bool {
    let (query, title) = (query.to_lowercase(), title.to_lowercase());
    let name = title.strip_suffix("(wikipedia)").unwrap_or(&title);
    name.split(|c: char| c.is_whitespace() || c.is_ascii_punctuation()).filter(|w| w.chars().count() >= 3 && !["the", "and", "for", "how", "what", "who", "why", "with", "from"].contains(w)).any(|w| {
        let letters: Vec<char> = w.chars().collect();
        // The start of a word is enough ("compression", "compressor"); Thai is written without spaces, so any piece of it.
        let piece = letters.len().min(5);
        let thai = letters.iter().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(c));
        letters.windows(piece).take(if thai { usize::MAX } else { 1 }).any(|p| query.contains(&p.iter().collect::<String>()))
    })
}

fn wiki_results(lang: &str, reply: &Value) -> Vec<Value> {
    let tags = regex::Regex::new(r"<[^>]*>").unwrap();
    let hits = reply["query"]["search"].as_array().map(Vec::as_slice).unwrap_or_default();
    hits.iter()
        .filter_map(|hit| {
            let title = hit["title"].as_str()?;
            let mut url = url::Url::parse(&format!("https://{lang}.wikipedia.org/wiki/")).ok()?;
            url.path_segments_mut().ok()?.pop_if_empty().push(&title.replace(' ', "_"));
            let snippet = tags.replace_all(hit["snippet"].as_str().unwrap_or_default(), "").replace("&quot;", "\"").replace("&amp;", "&").replace("&#039;", "'");
            Some(json!({ "title": format!("{title} (Wikipedia)"), "url": url.as_str(), "snippet": text(&json!(snippet), 600), "published": "" }))
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchInput {
    query: String,
    /// Other wordings of the question, searched at the same time.
    #[serde(default)]
    more: Vec<String>,
    /// How many of the best pages to read in full.
    #[serde(default)]
    read: usize,
    #[serde(default)]
    fresh: bool,
}

/// The wordings to search, each on one line and none twice; `None` when the first is not one.
fn wordings(query: &str, more: &[String]) -> Option<Vec<String>> {
    let tidy = |q: &str| Some(q.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|q| (2..=200).contains(&q.chars().count()) && !q.chars().any(char::is_control));
    let mut out = vec![tidy(query)?];
    for q in more.iter().filter_map(|q| tidy(q)) {
        if out.len() < MAX_QUERIES {
            push_new(&mut out, &q);
        }
    }
    Some(out)
}

/// The key, when the assistant may use the web now.
async fn web_key(s: &AppState) -> ApiResult<String> {
    if crate::admin_modules::setting(s, "ai").await["webSearch"] == false {
        return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_WEB_OFF", "Web search is switched off".into()));
    }
    Ok(task_ready(s, "chat").await?.ok_or_else(off)?.0)
}

/// `POST /v1/ai/web/search`: the web, for the assistant's `web_search` skill.
pub async fn search(State(s): State<AppState>, crate::auth::User(user): crate::auth::User, Json(input): Json<SearchInput>) -> ApiResult<Json<Value>> {
    let queries = wordings(&input.query, &input.more).ok_or_else(|| ApiError::bad("Search for 2-200 characters"))?;
    crate::ai_chat::check_rate(&user.sub, "web")?;
    let key = web_key(&s).await?;
    crate::ai_chat::check_day(&user.sub, "web", LOOKUPS_A_DAY)?;
    let found = look_up(&s, &key, &queries, input.read.min(MAX_READ), input.fresh).await;
    Ok(Json(json!({ "query": queries[0], "queries": queries, "results": found.results, "summary": found.summary, "provider": found.by })))
}

// ------------------------------------------------------------ reading a page

pub(crate) struct Page {
    pub by: String,
    pub title: String,
    pub text: String,
}

/// One page as text: Admin's reader when one is chosen, else the page itself,
/// else (a page that shows nothing to a plain reader) a reading service.
pub(crate) async fn read_page(s: &AppState, key: &str, url: &str) -> Result<Page> {
    // "403" may be what the page answered, not the reader: a short rest is enough.
    let this_page = || anyhow::anyhow!("could not read this page");
    let settings = crate::admin_modules::setting(s, "ai").await;
    let chosen = chosen(&settings, "fetchModel");
    if !chosen.is_empty() && !rests("fetch", &chosen) {
        match read_with(s, key, &chosen, url).await {
            Ok(page) if page.text.chars().count() >= THIN_PAGE => return Ok(page),
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(provider = %chosen, %error, "page reader failed; reading the page directly");
                rest("fetch", &chosen, &this_page());
            }
        }
    }
    let direct = read_directly(url).await;
    if let Ok(page) = &direct {
        if page.text.chars().count() >= THIN_PAGE {
            return direct;
        }
    }
    let services = by_order(&offers(s, key).await.fetch, FETCH_ORDER);
    for provider in services.into_iter().filter(|p| *p != chosen && !rests("fetch", p)).take(2) {
        match read_with(s, key, &provider, url).await {
            Ok(page) if !page.text.is_empty() => return Ok(page),
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%provider, %error, "page reader failed; trying the next one");
                rest("fetch", &provider, &this_page());
            }
        }
    }
    // A thin page is still what the page says.
    direct.and_then(|page| {
        ensure!(!page.text.is_empty(), "The page has no text to read");
        Ok(page)
    })
}

async fn read_with(s: &AppState, key: &str, provider: &str, url: &str) -> Result<Page> {
    let body = json!({ "url": url, "format": "markdown", "max_characters": MAX_PAGE, "provider": provider });
    let page = post(s, key, "/web/fetch", body, 18, 2 * 1024 * 1024).await?;
    let data = if page["data"].is_object() { &page["data"] } else { &page };
    Ok(Page { by: provider.to_owned(), title: text(&data["title"], 300), text: text(&data["content"]["text"], MAX_PAGE) })
}

async fn read_directly(url: &str) -> Result<Page> {
    tokio::time::timeout(Duration::from_secs(14), fetch_page(url)).await.context("The page took too long")?
}

/// Fetch a page and keep its words. Every hop is checked: the address, and
/// that it does not resolve to a private network (`sampledrive::public_get`).
async fn fetch_page(url: &str) -> Result<Page> {
    let jar = Arc::new(reqwest::cookie::Jar::default());
    let mut at = crate::sampledrive::safe_url(url)?;
    let mut reply = crate::sampledrive::public_get(&at, jar.clone()).await?;
    let mut hops = 0;
    while reply.status().is_redirection() {
        hops += 1;
        ensure!(hops <= 5, "The page redirects too often");
        let to = reply.headers().get("location").and_then(|v| v.to_str().ok()).context("Redirect has no location")?;
        at = crate::sampledrive::safe_url(at.join(to)?.as_str())?;
        reply = crate::sampledrive::public_get(&at, jar.clone()).await?;
    }
    ensure!(reply.status().is_success(), "The page answered HTTP {}", reply.status().as_u16());
    let kind = reply.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("text/html").to_lowercase();
    ensure!(kind.contains("html") || kind.starts_with("text/") || kind.contains("json") || kind.contains("xml"), "Not a page with text: {kind}");
    let bytes = crate::sampledrive::bounded_body(reply, MAX_HTML).await?;
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let (title, words) = if kind.contains("html") || kind.contains("xml") {
        tokio::task::spawn_blocking(move || page_words(&raw)).await?
    } else {
        (String::new(), text(&json!(raw), MAX_PAGE))
    };
    Ok(Page { by: "direct".into(), title, text: words })
}

/// Parts of a page that are not what it says.
const NOT_WORDS: &[&str] = &["script", "style", "noscript", "template", "svg", "iframe", "nav", "footer", "aside", "form", "button", "select", "dialog"];
/// Elements that start a new line.
const LINES: &[&str] = &["p", "div", "section", "article", "main", "li", "tr", "br", "h1", "h2", "h3", "h4", "h5", "h6", "dt", "dd", "table", "blockquote", "pre", "figure", "header"];

/// A page's title and words. Its own description comes first: pages drawn by a
/// script often say nothing else to a plain reader.
fn page_words(html: &str) -> (String, String) {
    let doc = Html::parse_document(html);
    let select = |css: &str| Selector::parse(css).expect("a fixed selector");
    let meta = |css: &str| doc.select(&select(css)).find_map(|m| m.value().attr("content")).map(|c| c.trim().to_owned()).filter(|c| !c.is_empty());
    let title = meta(r#"meta[property="og:title"]"#).or_else(|| doc.select(&select("title")).next().map(|t| t.text().collect::<String>())).unwrap_or_default();
    let about = meta(r#"meta[name="description"]"#).or_else(|| meta(r#"meta[property="og:description"]"#));
    let mut raw = String::new();
    let roots: Vec<ElementRef> = doc.select(&select("article, main, [role=main]")).collect();
    // The first one that holds enough; a page may have several small articles.
    for root in roots.into_iter().chain(doc.select(&select("body"))) {
        raw.clear();
        words_of(root, 0, &mut raw);
        if raw.chars().filter(|c| c.is_alphanumeric()).count() >= THIN_PAGE {
            break;
        }
    }
    let mut lines: Vec<String> = about.into_iter().collect();
    for line in raw.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() && lines.last() != Some(&line) {
            lines.push(line);
        }
    }
    (text(&json!(title.split_whitespace().collect::<Vec<_>>().join(" ")), 300), text(&json!(lines.join("\n")), MAX_PAGE))
}

fn words_of(el: ElementRef, depth: usize, out: &mut String) {
    // Nested this deep is not writing; it would only use up the stack.
    if depth > 200 || out.len() > 600_000 {
        return;
    }
    for child in el.children() {
        if let Some(words) = child.value().as_text() {
            out.push_str(words);
        } else if let Some(inner) = ElementRef::wrap(child) {
            let name = inner.value().name();
            if NOT_WORDS.contains(&name) {
                continue;
            }
            let line = LINES.contains(&name);
            if line {
                out.push('\n');
            }
            words_of(inner, depth + 1, out);
            if line {
                out.push('\n');
            } else if name == "td" || name == "th" {
                out.push(' ');
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FetchInput {
    url: String,
}

/// `POST /v1/ai/web/read`: one page as text, for the assistant's `read_page` skill.
pub async fn read(State(s): State<AppState>, crate::auth::User(user): crate::auth::User, Json(input): Json<FetchInput>) -> ApiResult<Json<Value>> {
    let url = safe_url(&input.url).ok_or_else(|| ApiError::bad("Give a public web address that starts with https://"))?;
    crate::ai_chat::check_rate(&user.sub, "web")?;
    let key = web_key(&s).await?;
    crate::ai_chat::check_day(&user.sub, "web", LOOKUPS_A_DAY)?;
    let page = read_page(&s, &key, &url).await.map_err(|error| {
        tracing::info!(%error, "page could not be read");
        ApiError(StatusCode::UNPROCESSABLE_ENTITY, "PAGE_UNREADABLE", "This page could not be read".into())
    })?;
    Ok(Json(json!({ "url": url, "title": page.title, "text": page.text, "provider": page.by })))
}

// ---------------------------------------------------------------- pictures

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageInput {
    prompt: String,
    #[serde(default)]
    size: Option<String>,
}

const SIZES: &[&str] = &["1024x1024", "1024x1536", "1536x1024"];

/// The kind of picture these bytes are; `None` for anything else.
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// A picture as the app shows it: real picture bytes, in the page itself.
fn picture_src(bytes: &[u8]) -> Result<String> {
    let kind = picture_kind(bytes).context("Not a picture")?;
    if bytes.len() <= MAX_PICTURE {
        return Ok(format!("data:{kind};base64,{}", STANDARD.encode(bytes)));
    }
    // Too heavy to pass on as it is: the same picture as a JPEG.
    let mut small = std::io::Cursor::new(Vec::new());
    image::load_from_memory(bytes)?.to_rgb8().write_to(&mut small, image::ImageFormat::Jpeg)?;
    ensure!(small.get_ref().len() <= MAX_PICTURE, "The picture is too large");
    Ok(format!("data:image/jpeg;base64,{}", STANDARD.encode(small.get_ref())))
}

/// The bytes of a picture 9router answered with: in the answer, or behind a public link.
async fn picture_bytes(made: &Value) -> Result<Vec<u8>> {
    if let Some(b64) = made["b64_json"].as_str().filter(|b| !b.is_empty()) {
        let b64 = b64.split_once("base64,").map_or(b64, |(_, data)| data);
        return Ok(STANDARD.decode(b64.trim())?);
    }
    let url = made["url"].as_str().filter(|u| !u.is_empty()).context("The image model made no picture")?;
    if let Some((_, data)) = url.strip_prefix("data:").and_then(|u| u.split_once("base64,")) {
        return Ok(STANDARD.decode(data.trim())?);
    }
    let url = crate::sampledrive::safe_url(url)?;
    let reply = crate::sampledrive::public_get(&url, Arc::new(reqwest::cookie::Jar::default())).await?;
    ensure!(reply.status().is_success(), "The picture's link answered HTTP {}", reply.status().as_u16());
    crate::sampledrive::bounded_body(reply, 20 * 1024 * 1024).await
}

/// One picture by one model, as the app shows it.
async fn draw_with(s: &AppState, key: &str, model: &str, prompt: &str, size: &str, seconds: u64) -> Result<String> {
    let body = json!({ "model": model, "prompt": prompt, "n": 1, "size": size, "response_format": "b64_json" });
    let made = post(s, key, "/images/generations", body, seconds, MAX_PICTURE_ANSWER).await?;
    let first = made["data"].as_array().and_then(|d| d.first()).context("The image model made no picture")?;
    let bytes = picture_bytes(first).await?;
    tokio::task::spawn_blocking(move || picture_src(&bytes)).await?
}

/// Make one picture, with the next model when one cannot. Resolves to how the
/// app shows it and the model that made it; `None` when no model is set up.
pub(crate) async fn draw(s: &AppState, key: &str, prompt: &str, size: &str) -> Result<Option<(String, String)>> {
    let settings = crate::admin_modules::setting(s, "ai").await;
    let chain = awake("image", picture_chain(&chosen(&settings, "imageModel"), &offers(s, key).await));
    let started = Instant::now();
    let mut failed = None;
    for model in chain {
        let left = PICTURE_SECONDS.saturating_sub(started.elapsed().as_secs());
        // Too late for another one, or its provider just said no to this job.
        if left < 15 || (failed.is_some() && rests("image", &model)) {
            continue;
        }
        match draw_with(s, key, &model, prompt, size, left).await {
            Ok(src) => {
                worked("image", &model);
                return Ok(Some((src, model)));
            }
            Err(error) => {
                tracing::warn!(%model, %error, "a picture model failed; trying the next one");
                rest("image", &model, &error);
                failed = Some(error);
            }
        }
    }
    failed.map_or(Ok(None), Err)
}

/// `POST /v1/ai/image`: a picture the user confirmed, for the `make_image` action.
pub async fn image(State(s): State<AppState>, crate::auth::User(user): crate::auth::User, Json(input): Json<ImageInput>) -> ApiResult<Json<Value>> {
    let prompt = input.prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(3..=1000).contains(&prompt.chars().count()) || prompt.chars().any(char::is_control) {
        return Err(ApiError::bad("Describe the picture in 3-1000 characters"));
    }
    let not_set_up = || ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_IMAGE_OFF", "Pictures are not set up yet".into());
    if crate::admin_modules::setting(&s, "ai").await["images"] == false {
        return Err(not_set_up());
    }
    crate::ai_chat::check_rate(&user.sub, "image")?;
    let (key, _) = task_ready(&s, "chat").await?.ok_or_else(off)?;
    crate::ai_chat::check_day(&user.sub, "image", PICTURES_A_DAY)?;
    let size = input.size.as_deref().filter(|z| SIZES.contains(z)).unwrap_or("1024x1024");
    let failed = |error: anyhow::Error| {
        router_error(error);
        ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_IMAGE_FAILED", "None of the connected models could make this picture now".into())
    };
    let (src, model) = draw(&s, &key, &prompt, size).await.map_err(failed)?.ok_or_else(not_set_up)?;
    Ok(Json(json!({ "prompt": prompt, "images": [{ "src": src }], "model": model })))
}

fn off() -> ApiError {
    ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_CHAT_OFF", "The assistant is not available right now".into())
}

// ------------------------------------------------------------------- Admin

/// Admin: what 9router offers for each of the assistant's jobs, and who does each now.
pub async fn admin_jobs(State(s): State<AppState>, _staff: crate::rbac::Staff<crate::rbac::perm::SettingsWrite>) -> ApiResult<Json<Value>> {
    let key = ai_router::key(&s).await?.ok_or_else(|| ApiError::config("9router"))?;
    let chat = ai_router::model(&s).await?;
    Ok(Json(jobs(&s, &key, &chat).await))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JobTest {
    job: String,
}

/// Admin: do one job for real, to see who does it and how long it takes.
pub async fn admin_test(State(s): State<AppState>, _staff: crate::rbac::Staff<crate::rbac::perm::SettingsWrite>, Json(input): Json<JobTest>) -> ApiResult<Json<Value>> {
    let key = ai_router::key(&s).await?.ok_or_else(|| ApiError::config("9router"))?;
    let started = Instant::now();
    let (by, found) = match input.job.as_str() {
        "search" => {
            let found = search_web(&s, &key, "Camelot wheel harmonic mixing", false).await;
            (found.by, found.results.len())
        }
        "read" => {
            let page = read_page(&s, &key, "https://en.wikipedia.org/wiki/Harmonic_mixing").await.map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "PAGE_UNREADABLE", "This page could not be read".into()))?;
            (page.by, page.text.chars().count())
        }
        _ => return Err(ApiError::bad("Test search or read")),
    };
    Ok(Json(json!({ "job": input.job, "by": by, "found": found, "ms": started.elapsed().as_millis() as u64 })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered() -> Offers {
        read_offers(
            &json!({"data": [{"id": "MyAgent"}, {"id": "ag/gemini-3-flash"}, {"id": "ag/gemini-2.5-flash"}, {"id": "ag/gemini-3-flash-image"}, {"id": "cc/claude-haiku-4-5"}, {"id": "cx/gpt-5.4-mini"}, {"id": "bad\u{0}"}, {"id": ""}]}),
            &json!({"data": [{"id": "searxng/search", "kind": "webSearch"}, {"id": "exa/search", "kind": "webSearch"}, {"id": "tavily/search", "kind": "webSearch"}, {"id": "MySearch", "kind": "webSearch"}, {"id": "jina-reader/fetch", "kind": "webFetch"}]}),
            &json!({"data": [{"id": "ag/gemini-3-flash-image"}, {"id": "cx/gpt-image-2"}]}),
        )
    }

    #[test]
    fn web_providers_are_tried_from_the_best_to_the_one_that_needs_no_account() {
        let o = offered();
        assert_eq!(search_chain("", &o), ["tavily", "exa", "MySearch", "antigravity", "searxng"]);
        assert_eq!(search_chain("gemini", &o)[..2], ["gemini", "tavily"], "Admin's choice goes first");
        assert!(search_chain("", &Offers::default()).is_empty(), "then Wikipedia answers");
        assert_eq!(o.fetch, ["jina-reader"]);
    }

    #[test]
    fn pictures_and_checks_are_done_by_fitting_models() {
        let o = offered();
        assert_eq!(picture_chain("", &o), ["cx/gpt-image-2", "ag/gemini-3-flash-image"], "the next one when the best cannot");
        assert_eq!(picture_chain("ag/x", &o), ["ag/x"], "Admin's choice alone");
        assert!(picture_chain(OFF, &o).is_empty() && picture_chain("", &Offers::default()).is_empty());
        // The newest quick model of another family; never one that draws.
        assert_eq!(checker_chain("", "MyAgent", &o)[0], "ag/gemini-3-flash");
        assert_eq!(checker_chain("", "ag/gemini-3-pro", &o)[0], "cc/claude-haiku-4-5", "another family than the writer's");
        assert!(checker_chain(OFF, "MyAgent", &o).is_empty());
        assert!(checker_chain("MyAgent", "MyAgent", &o).is_empty(), "a model does not check itself");
        // Only checking and pictures can be left out.
        let off = json!({"verifierModel": "none", "imageModel": " none ", "searchModel": "none"});
        assert_eq!((chosen(&off, "verifierModel").as_str(), chosen(&off, "imageModel").as_str(), chosen(&off, "searchModel").as_str(), chosen(&off, "plannerModel").as_str()), (OFF, OFF, "", ""));
        assert_eq!(checker_chain("cx/gpt-5.4", "MyAgent", &o), ["cx/gpt-5.4"]);
        // The same model from several providers: each once, the newest by its version.
        let many = Offers { chat: ["openrouter/google/gemini-3-flash", "ag/gemini-3-flash", "ag/gemini-3.5-flash", "gemini/gemini-2.5-flash", "gemini/gemini-3.5-flash-live"].map(str::to_owned).into(), ..Offers::default() };
        assert_eq!(newest_of("gemini", "flash", &many), ["ag/gemini-3.5-flash", "openrouter/google/gemini-3-flash", "gemini/gemini-2.5-flash"]);
        assert_eq!(best_of([("gemini", "flash")].iter(), &many), ["ag/gemini-3.5-flash", "gemini/gemini-2.5-flash", "openrouter/google/gemini-3-flash"], "own accounts first");
    }

    #[test]
    fn answers_are_written_by_the_best_model_connected_then_the_main_one() {
        let ids = [
            "MyAgent", "openrouter/~anthropic/claude-sonnet-latest", "cu/claude-4.5-sonnet", "cc/claude-sonnet-4-6", "cc/claude-sonnet-5-6", "cc/claude-haiku-5-5", "gh/gpt-4o-mini", "gh/gpt-4.1-2025-04-14", "gh/gpt-4o-2024-11-20", "cx/gpt-6-luna-review",
            "cx/gpt-6-luna[1m]", "cx/gpt-6-luna", "cx/gpt-5.6-luna", "gemini/gemini-3.1-pro-preview", "gemini/gemini-pro-latest", "gemini/gemini-3-pro-image",
        ];
        let o = Offers { chat: ids.map(str::to_owned).into(), ..Offers::default() };
        assert_eq!(thinker_chain("", "MyAgent", &o), ["cc/claude-sonnet-5-6", "cu/claude-4.5-sonnet", "cx/gpt-6-luna", "gh/gpt-4.1-2025-04-14", "gemini/gemini-pro-latest", "MyAgent"]);
        assert_eq!(thinker_chain("cx/gpt-6-luna", "MyAgent", &o), ["cx/gpt-6-luna", "MyAgent"], "Admin's choice, then the main model");
        assert_eq!(thinker_chain("", "MyAgent", &Offers::default()), ["MyAgent"]);
        assert_eq!(checker_chain("", "cc/claude-sonnet-5-6", &o)[..2], ["cx/gpt-6-luna", "gh/gpt-4.1-2025-04-14"], "another maker reads it");
        assert_eq!([version("claude-sonnet-5-6"), version("claude-4.5-sonnet"), version("claude-haiku-4-5-20251001"), version("gpt-4-0613"), version("gpt-oss")], [(5, 6), (4, 5), (4, 5), (4, 0), (0, 0)]);
    }

    #[test]
    fn a_provider_that_failed_rests_and_the_others_go_on() {
        let chain = || vec!["rest-a".to_owned(), "rest-b".to_owned()];
        let late = || anyhow::anyhow!("timed out");
        rest("test", "rest-a", &late());
        assert_eq!(awake("test", chain()), ["rest-b"]);
        rest("test", "rest-b", &late());
        assert_eq!(awake("test", chain()), ["rest-a", "rest-b"], "all resting: try them anyway");
        assert_eq!(awake("other", chain()).len(), 2, "per job");
    }

    #[test]
    fn what_keeps_failing_rests_longer_until_it_works() {
        let strikes = || resting().lock().unwrap().get("again a/one").map(|r| r.strikes);
        let left = || resting().lock().unwrap().get("again a/one").map(|r| r.until.saturating_duration_since(Instant::now()).as_secs_f64() / 60.0).unwrap_or_default().round();
        let fail = || rest("again", "a/one", &anyhow::anyhow!("timed out"));
        let wake = || resting().lock().unwrap().get_mut("again a/one").unwrap().until = Instant::now();
        fail();
        fail();
        assert_eq!((strikes(), left()), (Some(1), 5.0), "failing twice at once is one failure");
        wake();
        fail();
        assert_eq!((strikes(), left()), (Some(2), 10.0));
        for _ in 0..12 {
            wake();
            fail();
        }
        assert_eq!(left(), 120.0, "never more than two hours");
        worked("again", "a/one");
        assert_eq!((strikes(), rests("again", "a/one")), (None, false));
    }

    #[test]
    fn an_account_without_the_right_rests_with_all_its_models() {
        let said = |status: u16, said: &str| anyhow::Error::from(ai_router::Refused { status: StatusCode::from_u16(status).unwrap(), said: said.into() });
        let models = || ["free/one", "free/two", "paid/one"].map(str::to_owned).to_vec();
        rest("draw", "free/one", &said(403, "No account entitled to image generation"));
        assert_eq!(awake("draw", models()), ["paid/one"]);
        rest("read", "free/one", &said(503, "[free/one] [402]: Insufficient credits"));
        assert_eq!(awake("read", models()), ["paid/one"], "the provider's own status counts");
        rest("ask", "free/one", &said(429, "You exceeded your current quota"));
        assert_eq!(awake("ask", models()), ["free/two", "paid/one"], "a quota is the model's own");
        assert!(rest_after(&said(503, "[glm/x] [429]: Insufficient balance")).1 && !rest_after(&said(400, "The requested model is not supported.")).1);
        assert!(rest_after(&said(403, "")).0 > rest_after(&said(429, "")).0 && rest_after(&said(429, "")).0 > rest_after(&said(500, "")).0);
    }

    #[test]
    fn only_public_web_addresses_are_read() {
        assert_eq!(safe_url(" https://en.wikipedia.org/wiki/Camelot_Wheel ").as_deref(), Some("https://en.wikipedia.org/wiki/Camelot_Wheel"));
        assert_eq!(safe_url("http://example.com/a#b").as_deref(), Some("https://example.com/a"));
        for bad in [
            "file:///etc/passwd", "javascript:alert(1)", "https://", "https://user:pw@host.com/x", "https://a b/c", "ftp://x.com", "http://127.0.0.1/", "https://10.0.0.8/x", "https://[::1]/", "http://localhost/", "https://db.internal/x", "https://nas.local/",
            "https://example.com:8080/", "http://169.254.169.254/latest/meta-data",
        ] {
            assert!(safe_url(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn search_results_keep_title_page_and_snippet() {
        let raw = json!({"results": [
            {"title": "Blinding Lights", "url": "https://songbpm.com/x", "snippet": "171 BPM, F minor", "published_at": "2020-01-01"},
            {"title": "again", "url": "https://songbpm.com/x"},
            {"title": "no url"},
            {"title": "bad", "url": "javascript:x"},
            {"title": "words in content", "url": "https://a.example/b", "snippet": "", "content": "from the page"}
        ]});
        let r = search_results(&raw);
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!((&r[0]["url"], &r[0]["snippet"]), (&json!("https://songbpm.com/x"), &json!("171 BPM, F minor")));
        assert_eq!(r[1]["snippet"], "from the page");
        let nested = json!({"data": {"results": [{"title": "t", "link": "https://a.example/b", "content": "c"}]}});
        assert_eq!(search_results(&nested)[0]["snippet"], "c");
    }

    #[test]
    fn a_model_is_told_to_search_and_stray_pages_are_left_out() {
        assert_eq!(search_words("tavily", "tight sub bass"), "tight sub bass");
        assert!(search_words("antigravity", "tight sub bass").starts_with("Search the web") && search_words("gemini", "tight sub bass").ends_with(": tight sub bass"));
        for (query, title) in [("Blinding Lights The Weeknd key", "Blinding Lights (Wikipedia)"), ("how does a compressor work", "Dynamic range compression"), ("ทำไมท้องฟ้าเป็นสีฟ้า", "ท้องฟ้า"), ("why is the sky blue", "Sky")] {
            assert!(titled_for(query, title), "{query}: {title}");
        }
        for (query, title) in [("how to make tight sub bass", "Dry suit (Wikipedia)"), ("15% of 2490", "Body mass index"), ("ทำซับเบสให้แน่น", "ท้องฟ้า")] {
            assert!(!titled_for(query, title), "{query}: {title}");
        }
    }

    #[test]
    fn a_page_several_searches_found_comes_first() {
        let r = |u: &str| json!({ "url": u });
        let (a, b) = ([r("1"), r("2"), r("3")], [r("2"), r("4")]);
        let order: Vec<Value> = ranked(&[&a, &b]).iter().map(|x| x["url"].clone()).collect();
        assert_eq!(order, ["2", "1", "4", "3"]);
        assert!(ranked(&[]).is_empty());
    }

    #[test]
    fn a_question_is_searched_in_a_few_clean_wordings() {
        let more = ["b  b".to_owned(), "a a".to_owned(), "x".to_owned(), "c".repeat(201), "dd".to_owned(), "ee".to_owned(), "ff".to_owned()];
        assert_eq!(wordings(" a  a ", &more).unwrap(), ["a a", "b b", "dd", "ee"]);
        assert!(wordings("a", &more).is_none());
    }

    #[test]
    fn a_long_page_is_kept_to_what_was_asked() {
        let filler = |n: usize| (0..n).map(|i| format!("Paragraph {i} is about nothing in particular at all, really.")).collect::<Vec<_>>().join("\n");
        let page = format!("Song facts\n{}\nMusical key\nF minor\n{}\nRelease year\n2019", filler(60), filler(60));
        let kept = best_parts(&page, &["Blinding Lights musical key release".to_owned()], 1_000);
        assert!(kept.starts_with("Song facts\n") && kept.contains("Musical key\nF minor") && kept.contains("Release year\n2019"), "{kept}");
        assert!(kept.chars().count() <= 1_000 + 40 && kept.contains("…"));
        assert_eq!(best_parts("short", &[], 100), "short");
        assert!(best_parts(&"ก".repeat(9_000), &["คำ".to_owned()], 1_000).chars().count() <= 1_010, "one endless line");
    }

    #[test]
    fn pages_without_words_are_not_read() {
        assert!(has_words("https://songbpm.com/@the-weeknd/blinding-lights") && has_words("https://phoenix.com/"));
        for none in ["https://www.youtube.com/watch?v=1", "https://youtu.be/1", "https://x.com/a", "https://open.spotify.com/track/1"] {
            assert!(!has_words(none), "{none}");
        }
    }

    #[test]
    fn wikipedia_answers_become_results_with_real_links() {
        let r = wiki_results("en", &json!({"query": {"search": [{"title": "Blinding Lights", "snippet": "a <span class=\"x\">song</span> by &quot;The Weeknd&quot;"}, {"title": "AC/DC & co", "snippet": ""}]}}));
        assert_eq!((&r[0]["url"], &r[0]["snippet"]), (&json!("https://en.wikipedia.org/wiki/Blinding_Lights"), &json!("a song by \"The Weeknd\"")));
        assert_eq!(r[1]["url"], "https://en.wikipedia.org/wiki/AC%2FDC_&_co");
        assert!(wiki_results("en", &Value::Null).is_empty());
    }

    #[test]
    fn a_page_is_read_as_its_own_words() {
        let filler = "Harmonic mixing keeps neighbouring keys together. ".repeat(12);
        let html = format!(
            "<html><head><title>Site</title><meta property=\"og:title\" content=\"Camelot  Wheel\"><meta name=\"description\" content=\"8A is A minor.\"><style>.x{{}}</style></head>\
             <body><nav>Home Shop</nav><article>short</article><main><h1>Wheel</h1><p>One <b>bold</b> word.</p><script>steal()</script><table><tr><td>8A</td><td>A minor</td></tr></table><p>{filler}</p></main><footer>Terms</footer></body></html>"
        );
        let (title, words) = page_words(&html);
        assert_eq!(title, "Camelot Wheel");
        assert!(words.starts_with("8A is A minor.\nWheel\nOne bold word.\n8A A minor\nHarmonic mixing"), "{words}");
        for left_out in ["Home Shop", "steal", "Terms", "short"] {
            assert!(!words.contains(left_out), "{left_out}");
        }
        // Nesting that would use up the stack is cut, not followed.
        let deep = format!("<body>{}deep{}</body>", "<div>".repeat(5000), "</div>".repeat(5000));
        assert!(!page_words(&deep).1.contains("deep"));
    }

    #[test]
    fn only_real_pictures_are_passed_on() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert!(picture_src(png.get_ref()).unwrap().starts_with("data:image/png;base64,iVBOR"));
        assert!(picture_src(b"<svg onload=alert(1)>").is_err());
        assert_eq!(picture_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(picture_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
    }

    #[tokio::test]
    async fn a_picture_comes_from_the_answer_and_never_from_this_network() {
        let b64 = STANDARD.encode(b"\x89PNG\r\n\x1a\nrest");
        assert_eq!(picture_bytes(&json!({"b64_json": b64})).await.unwrap(), b"\x89PNG\r\n\x1a\nrest");
        assert_eq!(picture_bytes(&json!({"url": format!("data:image/png;base64,{b64}")})).await.unwrap().len(), 12);
        assert!(picture_bytes(&json!({"url": "http://127.0.0.1/a.png"})).await.is_err());
        assert!(picture_bytes(&json!({"b64_json": "", "revised_prompt": "x"})).await.is_err());
    }
}
