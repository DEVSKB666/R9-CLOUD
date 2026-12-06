//! Owner-only SampleDrive discovery. Source links never enter the customer catalog.
use crate::{
    error::{ApiError, ApiResult},
    AppState,
};
use anyhow::{ensure, Context, Result};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use std::{
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use url::Url;

pub(crate) const API: &str = "https://www.sampledrive.org/wp-json/wp/v2/posts";
const UA: &str = "Mozilla/5.0 (compatible; SampleVault/0.1)";
pub(crate) const MAX_ARCHIVE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Pack {
    pub id: i64,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub size: String,
    #[serde(default)]
    pub download: String,
    #[serde(default)]
    pub direct: String,
    #[serde(default = "category")]
    pub category: String,
}
fn category() -> String {
    "Sample Packs".into()
}
fn selector(s: &str) -> Selector {
    Selector::parse(s).expect("static selector")
}
fn text(html: &str) -> String {
    Html::parse_fragment(html)
        .root_element()
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub(crate) fn parse_post(p: &Value) -> Result<Pack> {
    let html = p["content"]["rendered"]
        .as_str()
        .context("Post has no content")?;
    let doc = Html::parse_fragment(html);
    let download = doc
        .select(&selector("a[href]"))
        .filter_map(|a| a.value().attr("href"))
        .find(|s| {
            Url::parse(s)
                .ok()
                .is_some_and(|u| matches!(u.host_str(), Some("link99.bid" | "www.link99.bid")))
        })
        .unwrap_or_default()
        .to_owned();
    let re = Regex::new(r"(?i)(?:size\s*:\s*|\|\s*)(\d+(?:[.,]\d+)?\s*(?:[KMGT]i?B|bytes?))\b")?;
    let size = re
        .captures(&text(html))
        .map(|c| c[1].to_owned())
        .unwrap_or_default();
    Ok(Pack {
        id: p["id"].as_i64().context("Post has no ID")?,
        title: text(p["title"]["rendered"].as_str().unwrap_or("")),
        url: p["link"].as_str().unwrap_or("").into(),
        size,
        download,
        direct: String::new(),
        category: category(),
    })
}
pub(crate) fn validate_pack(p: &Pack) -> Result<()> {
    ensure!(
        p.id > 0 && !p.title.trim().is_empty() && p.title.len() <= 1024,
        "Invalid pack ID or title"
    );
    ensure!(
        p.category == "Sample Packs",
        "Only Sample Packs can be imported"
    );
    let post = safe_url(&p.url)?;
    ensure!(
        matches!(
            post.host_str(),
            Some("sampledrive.org" | "www.sampledrive.org")
        ),
        "Post URL must belong to SampleDrive"
    );
    ensure!(p.size.len() <= 80, "Invalid size");
    for value in [&p.download, &p.direct] {
        if !value.is_empty() {
            safe_url(value)?;
        }
    }
    Ok(())
}
pub(crate) async fn save(s: &AppState, packs: &[Pack], actor: &str) -> Result<()> {
    for p in packs {
        validate_pack(p)?;
    }
    let mut tx = s.db.begin().await?;
    for p in packs {
        sqlx::query("INSERT INTO sampledrive_packs(id,title,url,size,download,direct,scraped_at) VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(id) DO UPDATE SET title=excluded.title,url=excluded.url,size=excluded.size,download=excluded.download,direct=CASE WHEN excluded.direct='' THEN sampledrive_packs.direct ELSE excluded.direct END,scraped_at=excluded.scraped_at")
            .bind(p.id).bind(&p.title).bind(&p.url).bind(&p.size).bind(&p.download).bind(&p.direct).bind(crate::routes::now()).execute(&mut *tx).await?;
    }
    crate::metadata::audit_tx(
        &mut tx,
        actor,
        "sampledrive.discovered",
        "sampledrive",
        json!(null),
        json!({"count":packs.len()}),
        "Owner imported Sample Packs metadata",
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
#[derive(Deserialize, Default)]
pub struct ListQuery {
    #[serde(default)]
    text: String,
    #[serde(default)]
    offset: u32,
}
pub async fn list(
    State(s): State<AppState>,
    _owner: crate::rbac::Staff<crate::rbac::perm::Read>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Json<Value>> {
    if q.text.len() > 200 {
        return Err(ApiError::bad("Search is too long"));
    }
    let pattern = format!("%{}%", q.text.to_lowercase());
    let rows = sqlx::query("SELECT p.*,COALESCE(r.url,'') AS resolved FROM sampledrive_packs p LEFT JOIN sampledrive_resolutions r ON r.post_id=p.id WHERE LOWER(p.title) LIKE $1 ORDER BY p.id DESC LIMIT 50 OFFSET $2").bind(&pattern).bind(i64::from(q.offset)).fetch_all(&s.db).await?;
    let total: i64 =
        sqlx::query("SELECT COUNT(*) AS n FROM sampledrive_packs WHERE LOWER(title) LIKE $1")
            .bind(&pattern)
            .fetch_one(&s.db)
            .await?
            .try_get("n")?;
    let packs = rows.iter().map(|r| json!({"id":r.get::<i64,_>("id"),"title":r.get::<String,_>("title"),"url":r.get::<String,_>("url"),"size":r.get::<String,_>("size"),"download":r.get::<String,_>("download"),"direct":r.get::<String,_>("direct"),"resolved":r.get::<String,_>("resolved"),"category":"Sample Packs"})).collect::<Vec<_>>();
    let rows = sqlx::query("SELECT j.*,p.title FROM sampledrive_jobs j JOIN sampledrive_packs p ON p.id=j.post_id ORDER BY j.created_at DESC LIMIT 100").fetch_all(&s.db).await?;
    let jobs = rows.iter().map(|r| json!({"id":r.get::<String,_>("id"),"postId":r.get::<i64,_>("post_id"),"rootId":r.get::<String,_>("root_id"),"title":r.get::<String,_>("title"),"state":r.get::<String,_>("state"),"phase":r.get::<String,_>("phase"),"error":r.get::<String,_>("error"),"downloadedBytes":r.get::<i64,_>("downloaded_bytes"),"totalBytes":r.get::<i64,_>("total_bytes"),"uploadedBytes":r.get::<i64,_>("uploaded_bytes"),"completedFiles":r.get::<i64,_>("completed_files"),"totalFiles":r.get::<i64,_>("total_files")})).collect::<Vec<_>>();
    let roots = s
        .sources
        .catalog
        .roots()?
        .into_iter()
        .filter(|r| r.enabled)
        .collect::<Vec<_>>();
    Ok(Json(
        json!({"packs":packs,"total":total,"jobs":jobs,"roots":roots,"connected":crate::sources::Sources::configured(&s)}),
    ))
}
#[derive(Deserialize)]
pub struct SyncInput {
    #[serde(default = "one")]
    page: u32,
}
fn one() -> u32 {
    1
}
pub async fn sync(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Json(input): Json<SyncInput>,
) -> ApiResult<Json<Value>> {
    if input.page == 0 || input.page > 10000 {
        return Err(ApiError::bad("Invalid page"));
    }
    let packs = fetch_page(input.page).await.map_err(|e| {
        ApiError(
            axum::http::StatusCode::BAD_GATEWAY,
            "SAMPLEDRIVE_ERROR",
            e.to_string(),
        )
    })?;
    save(&s, &packs, &owner.sub).await.map_err(ApiError::from)?;
    Ok(Json(
        json!({"count":packs.len(),"page":input.page,"hasMore":packs.len()==100,"nextPage":input.page+1}),
    ))
}
pub(crate) async fn fetch_page(page: u32) -> Result<Vec<Pack>> {
    let mut url = Url::parse(API)?;
    url.query_pairs_mut().extend_pairs(&[
        ("categories", "280"),
        ("per_page", "100"),
        ("page", &page.to_string()),
        ("_fields", "id,title,link,content,categories"),
    ]);
    let response = public_get(&url, Arc::new(reqwest::cookie::Jar::default())).await?;
    let status = response.status();
    let bytes = bounded_body(response, 16 * 1024 * 1024).await?;
    let value: Value =
        serde_json::from_slice(&bytes).context("SampleDrive returned HTML instead of API data")?;
    if status.as_u16() == 400 && value["code"] == "rest_post_invalid_page_number" {
        return Ok(vec![]);
    }
    ensure!(
        status.is_success(),
        "SampleDrive API returned HTTP {}",
        status.as_u16()
    );
    value
        .as_array()
        .context("Invalid posts response")?
        .iter()
        .map(parse_post)
        .collect()
}
#[derive(Deserialize)]
pub struct JsonInput {
    packs: Vec<Pack>,
}
pub async fn import_json(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Json(input): Json<JsonInput>,
) -> ApiResult<Json<Value>> {
    if input.packs.is_empty() || input.packs.len() > 1000 {
        return Err(ApiError::bad("Import 1–1000 packs per request"));
    }
    for p in &input.packs {
        validate_pack(p).map_err(|e| ApiError::bad(e.to_string()))?;
    }
    save(&s, &input.packs, &owner.sub).await?;
    Ok(Json(json!({"count":input.packs.len()})))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportInput {
    post_id: i64,
    root_id: String,
    #[serde(default)]
    direct_url: Option<String>,
}
pub async fn enqueue(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Json(input): Json<ImportInput>,
) -> ApiResult<Json<Value>> {
    if !crate::sources::Sources::configured(&s) {
        return Err(ApiError::config("Google Drive"));
    }
    if !s
        .sources
        .catalog
        .roots()?
        .iter()
        .any(|r| r.id == input.root_id && r.enabled)
    {
        return Err(ApiError::bad("Choose an enabled Drive source"));
    }
    let row = sqlx::query("SELECT download,direct FROM sampledrive_packs WHERE id=$1")
        .bind(input.post_id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if let Some(value) = input.direct_url.as_deref().filter(|v| !v.is_empty()) {
        safe_url(value).map_err(|e| ApiError::bad(e.to_string()))?;
    }
    let saved_direct: String = row.get("direct");
    if input
        .direct_url
        .as_deref()
        .unwrap_or(&saved_direct)
        .is_empty()
        && row.get::<String, _>("download").is_empty()
    {
        return Err(ApiError::bad("Provide a direct archive URL for this pack"));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = crate::routes::now();
    let mut tx = s.db.begin().await?;
    if let Some(value) = input.direct_url.as_deref() {
        sqlx::query("UPDATE sampledrive_packs SET direct=$1 WHERE id=$2")
            .bind(value)
            .bind(input.post_id)
            .execute(&mut *tx)
            .await?;
    }
    let changed = sqlx::query("INSERT INTO sampledrive_jobs(id,post_id,root_id,created_at,updated_at) VALUES($1,$2,$3,$4,$4) ON CONFLICT(post_id,root_id) DO NOTHING").bind(&id).bind(input.post_id).bind(&input.root_id).bind(now).execute(&mut *tx).await?.rows_affected();
    if changed == 0 {
        return Err(ApiError::conflict(
            "This pack already has an import in this source. Retry its existing job.",
        ));
    }
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "sampledrive.queued",
        &id,
        json!(null),
        json!({"postId":input.post_id,"rootId":input.root_id}),
        "Owner requested archive download and Drive import",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"id":id,"state":"queued"})))
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ActionInput {
    #[serde(default)]
    direct_url: Option<String>,
}
pub async fn action(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SourcesManage>,
    Path((id, action)): Path<(String, String)>,
    Json(input): Json<ActionInput>,
) -> ApiResult<Json<Value>> {
    if !["retry", "cancel"].contains(&action.as_str()) {
        return Err(ApiError::bad("Unknown import action"));
    }
    let state = if action == "retry" {
        "queued"
    } else {
        "cancelled"
    };
    let mut tx = s.db.begin().await?;
    if action == "retry" {
        if let Some(value) = input.direct_url.as_deref() {
            if !value.is_empty() {
                safe_url(value).map_err(|e| ApiError::bad(e.to_string()))?;
            }
            sqlx::query("UPDATE sampledrive_packs SET direct=$1 WHERE id=(SELECT post_id FROM sampledrive_jobs WHERE id=$2)").bind(value).bind(&id).execute(&mut *tx).await?;
        }
    }
    let updated = if action=="retry" {
        sqlx::query("UPDATE sampledrive_jobs SET state=$1,error='',updated_at=$2 WHERE id=$3 AND state IN ('failed','cancelled')")
    } else { sqlx::query("UPDATE sampledrive_jobs SET state=$1,error='',updated_at=$2 WHERE id=$3 AND state IN ('queued','running') AND phase!='publish'") }
        .bind(state).bind(crate::routes::now()).bind(&id).execute(&mut *tx).await?.rows_affected();
    if updated == 0 {
        return Err(ApiError::conflict(
            "Import cannot change state now. Refresh the list.",
        ));
    }
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        &format!("sampledrive.{action}"),
        &id,
        json!(null),
        json!({"state":state}),
        "Owner changed import queue",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"state":state})))
}
pub fn start(s: AppState) {
    crate::sampledrive_import::start(s);
}

// Validate and pin DNS for every hop: a redirect must never access local services.
pub(crate) fn safe_url(value: &str) -> Result<Url> {
    ensure!(
        value.len() <= 8192 && !value.chars().any(char::is_control),
        "Invalid URL"
    );
    let mut u = Url::parse(value)?;
    ensure!(
        matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none(),
        "Use an HTTP(S) URL without credentials"
    );
    ensure!(
        u.port().is_none_or(|p| p == 80 || p == 443),
        "Non-standard URL port"
    );
    if let Some(host) = u.host_str() {
        if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            ensure!(public_ip(ip), "Private network URLs are not allowed");
        }
        ensure!(
            host.contains('.') && !host.ends_with(".localhost") && !host.ends_with(".local"),
            "Private network URLs are not allowed"
        );
    } else {
        anyhow::bail!("URL has no host");
    }
    if u.scheme() == "http" {
        u.set_scheme("https").ok();
        if u.port() == Some(80) {
            u.set_port(None).ok();
        }
    }
    u.set_fragment(None);
    Ok(u)
}
fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..=127).contains(&b))
                || (a == 198 && (b == 18 || b == 19))
                || (a == 192 && b == 0 && c == 0))
        }
        IpAddr::V6(ip) => {
            let s = ip.segments();
            (s[0] & 0xe000) == 0x2000
                && !(s[0] == 0x2001 && (s[1] <= 0x1ff || s[1] == 0xdb8))
                && s[0] != 0x2002
        }
    }
}
async fn public_client(url: &Url, jar: Arc<reqwest::cookie::Jar>) -> Result<reqwest::Client> {
    let host = url.host_str().context("URL has no host")?;
    let addresses: Vec<SocketAddr> = tokio::time::timeout(
        Duration::from_secs(15),
        tokio::net::lookup_host((host, url.port_or_known_default().unwrap_or(443))),
    )
    .await??
    .collect();
    ensure!(
        !addresses.is_empty() && addresses.iter().all(|a| public_ip(a.ip())),
        "URL resolved to a private network"
    );
    Ok(reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .cookie_provider(jar)
        .resolve_to_addrs(host, &addresses)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(1800))
        .user_agent(UA)
        .build()?)
}
pub(crate) async fn public_get(
    url: &Url,
    jar: Arc<reqwest::cookie::Jar>,
) -> Result<reqwest::Response> {
    tokio::time::timeout(
        Duration::from_secs(30),
        public_client(url, jar).await?.get(url.clone()).send(),
    )
    .await?
    .context("Could not connect to download host")
}
pub(crate) async fn bounded_body(mut r: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(c) = tokio::time::timeout(Duration::from_secs(30), r.chunk()).await?? {
        ensure!(bytes.len() + c.len() <= max, "Response exceeds size limit");
        bytes.extend_from_slice(&c);
    }
    Ok(bytes)
}
fn advertises_archive(response: &reqwest::Response) -> bool {
    let disposition = response
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    disposition.contains(".zip") || disposition.contains(".rar")
}
enum Next {
    Url(String),
    Form {
        action: String,
        fields: Vec<(String, String)>,
        delay: u64,
        ajax: bool,
    },
}
fn next_link(html: &str, current: &Url) -> Result<Next> {
    let doc = Html::parse_document(html);
    for meta in doc.select(&selector("meta[http-equiv][content]")) {
        if meta
            .value()
            .attr("http-equiv")
            .is_some_and(|s| s.eq_ignore_ascii_case("refresh"))
        {
            if let Some(c) = Regex::new(r"(?i)url\s*=\s*(.+)$")?
                .captures(meta.value().attr("content").unwrap_or(""))
            {
                return Ok(Next::Url(c[1].trim().trim_matches(['\'', '"']).into()));
            }
        }
    }
    // Only literal assignments; never execute scripts or evaluate expressions.
    for script in doc.select(&selector("script:not([src])")) {
        let source = script.inner_html();
        let re = Regex::new(
            r#"(?:window\.)?location(?:\.href)?\s*(?:=\s*|\.replace\(\s*)["']([^"']+)["']"#,
        )?;
        if let Some(c) = re.captures(&source) {
            return Ok(Next::Url(c[1].replace("\\/", "/")));
        }
    }
    for a in doc.select(&selector("a[href]")) {
        let class = a.value().attr("class").unwrap_or("").to_lowercase();
        let label = a.text().collect::<String>().to_lowercase();
        let href = a.value().attr("href").unwrap_or("");
        if !href.starts_with(['#'])
            && !href.starts_with("javascript:")
            && (class
                .split_whitespace()
                .any(|c| matches!(c, "download" | "direct" | "get-link"))
                || label.contains("direct download")
                || label.contains("download now")
                || a.value().attr("download").is_some()
                || a.value().id() == Some("downloadButton"))
        {
            return Ok(Next::Url(href.into()));
        }
    }
    // Link99's public continuation forms require cookies and a real countdown.
    // CAPTCHA widgets on these hosts are often cosmetic — submit the hidden fields
    // and let the server decide; a real validation failure surfaces at the next hop.
    if matches!(current.host_str(), Some("link99.bid" | "www.link99.bid")) {
        if let Some(form) = doc
            .select(&selector("form#form-continue, form#go-link"))
            .next()
        {
            let ajax = form.value().id() == Some("go-link");
            let delay = if ajax {
                Regex::new(r#""counter_value"\s*:\s*(\d+)"#)?
                    .captures(html)
                    .and_then(|c| c[1].parse::<u64>().ok())
                    .unwrap_or(10)
                    .min(60)
            } else {
                0
            };
            let fields = form
                .select(&selector("input[type=hidden][name]"))
                .map(|i| {
                    (
                        i.value().attr("name").unwrap().into(),
                        i.value().attr("value").unwrap_or("").into(),
                    )
                })
                .collect();
            return Ok(Next::Form {
                action: form.value().attr("action").unwrap_or("").into(),
                fields,
                delay,
                ajax,
            });
        }
    }
    anyhow::bail!(
        "Host requires a browser, login or CAPTCHA. Provide a direct ZIP/RAR URL and retry."
    )
}
pub(crate) async fn resolve(value: &str) -> Result<reqwest::Response> {
    let jar = Arc::new(reqwest::cookie::Jar::default());
    let mut current = safe_url(value)?;
    let mut response = public_get(&current, jar.clone()).await?;
    for _ in 0..12 {
        if response.status().is_redirection() {
            let loc = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .context("Redirect has no location")?;
            current = safe_url(current.join(loc)?.as_str())?;
            response = public_get(&current, jar.clone()).await?;
            continue;
        }
        let status = response.status();
        ensure!(
            status.is_success(),
            "Download host returned HTTP {}",
            status.as_u16()
        );
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_lowercase();
        // Archive hosts frequently mislabel files as application/octet-stream or text/plain.
        // A filename hint can skip interstitial parsing, but download magic remains authoritative.
        if advertises_archive(&response)
            || (!content_type.contains("html")
                && !content_type.contains("json")
                && !content_type.starts_with("text/"))
        {
            return Ok(response);
        }
        if content_type.starts_with("text/")
            && response
                .content_length()
                .is_some_and(|n| n > 2 * 1024 * 1024)
        {
            anyhow::bail!(
                "Download host returned an oversized text response instead of an archive"
            );
        }
        let body = bounded_body(response, 2 * 1024 * 1024).await?;
        if content_type.contains("json") {
            let v: Value = serde_json::from_slice(&body)?;
            ensure!(
                v["status"] == "success",
                "Link host did not release a download URL"
            );
            current = safe_url(
                v["url"]
                    .as_str()
                    .context("Link host did not return a URL")?,
            )?;
            response = public_get(&current, jar.clone()).await?;
            continue;
        }
        let step = next_link(std::str::from_utf8(&body)?, &current)?;
        match step {
            Next::Url(href) => {
                current = safe_url(current.join(&href)?.as_str())?;
                response = public_get(&current, jar.clone()).await?;
            }
            Next::Form {
                action,
                fields,
                delay,
                ajax,
            } => {
                let target = safe_url(current.join(&action)?.as_str())?;
                ensure!(
                    target.origin() == current.origin(),
                    "Continuation form escaped the link host"
                );
                tokio::time::sleep(Duration::from_secs(delay)).await;
                let client = public_client(&target, jar.clone()).await?;
                let mut request = client
                    .post(target.clone())
                    .header("Referer", current.as_str())
                    .form(&fields);
                if ajax {
                    request = request.header("X-Requested-With", "XMLHttpRequest");
                }
                response = tokio::time::timeout(Duration::from_secs(30), request.send()).await??;
                current = target;
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    anyhow::bail!("Download redirect chain is too long")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "read-only requests to the live SampleDrive API and one download host"]
    async fn live_discovery_and_host_diagnostic() {
        let packs = fetch_page(1).await.unwrap();
        assert!(!packs.is_empty());
        let pack = packs.iter().find(|p| !p.download.is_empty()).unwrap();
        println!(
            "Discovered {} sample packs; first title: {}",
            packs.len(),
            pack.title
        );
        match resolve(&pack.download).await {
            Ok(response) => println!(
                "Resolved archive host: {}; HTTP {}",
                response.url().host_str().unwrap_or(""),
                response.status()
            ),
            Err(error) => println!("Source host requires manual recovery: {error}"),
        }
    }
    #[test]
    fn extracts_http_links_entities_and_sizes() {
        let p=parse_post(&json!({"id":7,"link":"https://www.sampledrive.org/pack/","title":{"rendered":"Bass &amp; <b>Drums</b>"},"content":{"rendered":"<div class='ub-notification-box'>Pack | 1.25 GB</div><a href='http://link99.bid/test?a=1&amp;b=2'>Download</a>"}})).unwrap();
        assert_eq!(p.title, "Bass & Drums");
        assert_eq!(p.size, "1.25 GB");
        assert_eq!(p.download, "http://link99.bid/test?a=1&b=2");
    }
    #[test]
    fn rejects_local_network_and_credentials() {
        for value in [
            "file:///etc/passwd",
            "http://localhost/a",
            "https://127.0.0.1/x",
            "https://[::1]/",
            "https://169.254.169.254/",
            "https://100.64.0.1/",
            "https://user:secret@example.com/x",
            "https://example.com:8787/a",
        ] {
            assert!(safe_url(value).is_err(), "{value}");
        }
        assert_eq!(safe_url("http://link99.bid/a").unwrap().scheme(), "https");
        assert!(!public_ip("::ffff:127.0.0.1".parse().unwrap()));
    }
    #[test]
    fn archive_filename_hint_accepts_misleading_text_mime() {
        let response = reqwest::Response::from(
            axum::http::Response::builder()
                .status(200)
                .header("content-type", "text/plain")
                .header("content-disposition", "attachment; filename=\"pack.zip\"")
                .body(Vec::new())
                .unwrap(),
        );
        assert!(advertises_archive(&response));
    }
    #[test]
    fn archive_filename_hint_does_not_accept_html_pages() {
        let response = reqwest::Response::from(
            axum::http::Response::builder()
                .status(200)
                .header("content-type", "text/html")
                .header("content-disposition", "inline; filename=\"challenge.html\"")
                .body(Vec::new())
                .unwrap(),
        );
        assert!(!advertises_archive(&response));
    }
    #[test]
    fn link99_captcha_page_submits_form_despite_captcha_widget() {
        let current = Url::parse("https://link99.bid/iHAqejgO").unwrap();
        let html = r#"<body class="captcha-page"><form id="form-continue"><input type="hidden" name="_csrfToken" value="token"></form></body>"#;
        let form = match next_link(html, &current) {
            Err(e) => panic!("expected Ok(Next::Form) but got error: {e}"),
            Ok(next) => next,
        };
        assert!(matches!(form, Next::Form { .. }), "expected Form variant");
    }
    #[test]
    fn parses_refresh_and_literal_redirect_without_executing_scripts() {
        let base = Url::parse("https://example.com/step/").unwrap();
        for html in [
            "<meta content=\"0; URL='../file.zip'\" http-equiv='refresh'>",
            "<script>window.location.href = '../file.zip';</script>",
        ] {
            assert!(matches!(next_link(html,&base).unwrap(),Next::Url(s) if s=="../file.zip"));
        }
        assert!(next_link("<a href='https://ads.invalid'>Click here</a>", &base).is_err());
    }
}

/// Backend-administrator CLI: seed one source page and export all discovered rows.
/// File transfers remain explicit Owner jobs in the desktop UI.
pub async fn sync_cli(s: &AppState, page: u32) -> Result<()> {
    ensure!((1..=10000).contains(&page), "Use a page from 1 to 10,000");
    ensure!(
        !s.config.owner_user_id.is_empty(),
        "Configure OWNER_USER_ID first"
    );
    let packs = fetch_page(page).await?;
    save(s, &packs, &s.config.owner_user_id).await?;
    let rows = sqlx::query(
        "SELECT p.id,p.title,p.url,p.size,p.download,CASE WHEN p.direct='' THEN COALESCE(r.url,'') ELSE p.direct END AS direct FROM sampledrive_packs p LEFT JOIN sampledrive_resolutions r ON r.post_id=p.id ORDER BY p.id DESC",
    )
    .fetch_all(&s.db)
    .await?;
    let all = rows
        .iter()
        .map(|r| Pack {
            id: r.get("id"),
            title: r.get("title"),
            url: r.get("url"),
            size: r.get("size"),
            download: r.get("download"),
            direct: r.get("direct"),
            category: category(),
        })
        .collect::<Vec<_>>();
    let dir = s.config.cloud_data_dir.join("sampledrive/exports");
    tokio::fs::create_dir_all(&dir).await?;
    tokio::fs::write(
        dir.join("sampledrive_packs.json"),
        serde_json::to_vec_pretty(&all)?,
    )
    .await?;
    let cell = |value: &str| {
        let safe = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            format!("'{value}")
        } else {
            value.into()
        };
        format!("\"{}\"", safe.replace('"', "\"\""))
    };
    let mut csv = String::from("\u{feff}id,title,category,size,download,direct,url\r\n");
    for p in &all {
        csv.push_str(
            &[
                p.id.to_string(),
                cell(&p.title),
                cell(&p.category),
                cell(&p.size),
                cell(&p.download),
                cell(&p.direct),
                cell(&p.url),
            ]
            .join(","),
        );
        csv.push_str("\r\n");
    }
    tokio::fs::write(dir.join("sampledrive_packs.csv"), csv).await?;
    println!(
        "Discovered {} packs on page {page}; {} stored in the Owner catalog.",
        packs.len(),
        all.len()
    );
    println!("JSON/CSV exports: {}", dir.display());
    Ok(())
}
