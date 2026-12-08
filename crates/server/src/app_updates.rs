//! Desktop updates. The app asks this server first (the GitHub `latest.json`
//! stays as a fallback): the server picks the release for the user's channel
//! (stable, or beta which also sees prereleases) from the releases the Admin
//! manages, and says when a version is too old to keep running.
//!
//! Signatures are made by the release workflow (minisign) and only passed
//! along here; the server holds no signing key.

use crate::{
    admin_modules::setting,
    error::ApiResult,
    rbac::{perm, Staff},
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use semver::Version;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Mutex, time::Duration};

/// "v0.2.0" or "0.2.0-beta.1"; anything else is not a release.
pub fn version_of(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().trim_start_matches('v')).ok()
}

/// True when `current` is older than `minimum` (an empty minimum never blocks).
pub fn below_minimum(current: &str, minimum: &str) -> bool {
    match (version_of(current), version_of(minimum)) {
        (Some(current), Some(minimum)) => current < minimum,
        _ => false,
    }
}

/// One release the app could move to.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub version: Version,
    pub manifest_url: String,
    pub notes: String,
    pub published_at: String,
}

/// The newest release for the channel, from the Admin's release list
/// (`fetch_releases` shape). Drafts never count; stable skips prereleases.
pub fn pick(releases: &Value, channel: &str) -> Option<Candidate> {
    releases["releases"]
        .as_array()?
        .iter()
        .filter(|r| r["draft"] != true)
        .filter(|r| channel == "beta" || r["channel"] == "stable")
        .filter_map(|r| {
            let version = version_of(r["tag"].as_str()?)?;
            if channel != "beta" && !version.pre.is_empty() {
                return None;
            }
            let manifest_url = r["assets"].as_array()?.iter().find(|a| a["name"] == "latest.json")?["url"].as_str()?.to_owned();
            Some(Candidate {
                version,
                manifest_url,
                notes: r["changelog"].as_str().unwrap_or_default().to_owned(),
                published_at: r["publishedAt"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// The Tauri updater answer for one platform from a release's `latest.json`.
pub fn platform_manifest(latest: &Value, candidate: &Candidate, target: &str, arch: &str) -> Option<Value> {
    let platforms = latest["platforms"].as_object()?;
    // Tauri names platforms "<os>-<arch>"; a universal macOS build serves both.
    let entry = platforms
        .get(&format!("{target}-{arch}"))
        .or_else(|| (target == "darwin").then(|| platforms.get("darwin-universal")).flatten())?;
    let url = entry["url"].as_str().filter(|u| u.starts_with("https://"))?;
    let signature = entry["signature"].as_str().filter(|s| !s.is_empty())?;
    Some(json!({
        "version": candidate.version.to_string(),
        "notes": candidate.notes,
        "pub_date": latest["pub_date"],
        "url": url,
        "signature": signature,
    }))
}

static MANIFESTS: Mutex<Option<HashMap<String, (std::time::Instant, Value)>>> = Mutex::new(None);

async fn latest_json(url: &str) -> Option<Value> {
    if let Some((at, value)) = MANIFESTS.lock().unwrap().get_or_insert_with(HashMap::new).get(url) {
        if at.elapsed() < Duration::from_secs(300) {
            return Some(value.clone());
        }
    }
    let response = reqwest::Client::builder()
        .user_agent("R9-CLOUD-updates")
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?
        .get(url)
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let value: Value = response.json().await.ok()?;
    MANIFESTS.lock().unwrap().get_or_insert_with(HashMap::new).insert(url.to_owned(), (std::time::Instant::now(), value.clone()));
    Some(value)
}

/// The channel to serve: what the app asked for, else the Admin's default.
async fn channel(s: &AppState, asked: Option<&str>) -> String {
    match asked {
        Some(c @ ("stable" | "beta")) => c.to_owned(),
        _ => setting(s, "updates").await["defaultChannel"].as_str().unwrap_or("stable").to_owned(),
    }
}

/// The app's own random installation id (a v4 UUID), or nothing.
pub fn install_id(headers: &HeaderMap) -> Option<String> {
    let id = headers.get("x-r9-install")?.to_str().ok()?.trim();
    uuid::Uuid::parse_str(id).ok().map(|u| u.to_string())
}

fn known(value: &str, allowed: &[&str]) -> bool {
    allowed.contains(&value)
}

/// Remembers which version an installation runs, for the Admin's version
/// counts. Best effort: an update check never fails because of it.
pub(crate) async fn remember(s: &AppState, id: &str, version: &Version, target: &str, arch: &str, channel: &str) {
    if !known(target, &["windows", "darwin", "linux"]) || !known(arch, &["x86_64", "aarch64", "i686", "armv7"]) {
        return;
    }
    let result = sqlx::query(
        "INSERT INTO app_installs(install_id,version,target,arch,channel,last_seen) VALUES($1,$2,$3,$4,$5,$6) \
         ON CONFLICT(install_id) DO UPDATE SET version=excluded.version,target=excluded.target,arch=excluded.arch,channel=excluded.channel,last_seen=excluded.last_seen",
    )
    .bind(id)
    .bind(version.to_string())
    .bind(target)
    .bind(arch)
    .bind(channel)
    .bind(crate::routes::now())
    .execute(&s.db)
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "could not record the app version");
    }
}

/// Versions in use by installations seen in the last 30 days, newest first.
pub async fn installs(s: &AppState) -> ApiResult<Value> {
    let day = 86_400_000i64;
    let now = crate::routes::now();
    // Installations unseen for 180 days are gone; keep the table small.
    sqlx::query("DELETE FROM app_installs WHERE last_seen<$1").bind(now - 180 * day).execute(&s.db).await?;
    let rows = sqlx::query(
        "SELECT version,target,channel,COUNT(*) AS n,MAX(last_seen) AS seen FROM app_installs WHERE last_seen>=$1 GROUP BY version,target,channel",
    )
    .bind(now - 30 * day)
    .fetch_all(&s.db)
    .await?;
    use sqlx::Row;
    let mut list = Vec::new();
    for row in rows {
        list.push(json!({
            "version": row.try_get::<String, _>("version")?,
            "target": row.try_get::<String, _>("target")?,
            "channel": row.try_get::<String, _>("channel")?,
            "installs": row.try_get::<i64, _>("n")?,
            "lastSeen": row.try_get::<i64, _>("seen")?,
        }));
    }
    list.sort_by(|a, b| {
        let v = |x: &Value| version_of(x["version"].as_str().unwrap_or_default());
        v(b).cmp(&v(a)).then(b["installs"].as_i64().cmp(&a["installs"].as_i64()))
    });
    Ok(json!(list))
}

/// What each channel hands out right now, as the app's update check sees it.
pub fn delivery(releases: &Value) -> Value {
    let one = |channel: &str| pick(releases, channel).map(|c| json!({"version": c.version.to_string(), "publishedAt": c.published_at}));
    json!({"stable": one("stable"), "beta": one("beta")})
}

/// Forgets the cached newest releases (after the Admin edits one).
pub fn forget() {
    *LATEST.lock().unwrap() = None;
}

#[derive(Deserialize)]
pub struct UpdateQuery {
    channel: Option<String>,
}

/// `GET /v1/desktop/update/{target}/{arch}/{current}`: the Tauri updater
/// endpoint. 204 when the app is up to date or nothing fits its platform.
pub async fn manifest(
    State(s): State<AppState>,
    headers: HeaderMap,
    Path((target, arch, current)): Path<(String, String, String)>,
    Query(q): Query<UpdateQuery>,
) -> ApiResult<Response> {
    let none = || Ok(StatusCode::NO_CONTENT.into_response());
    let Some(current) = version_of(&current) else { return none() };
    let channel = channel(&s, q.channel.as_deref()).await;
    if let Some(id) = install_id(&headers) {
        remember(&s, &id, &current, &target, &arch, &channel).await;
    }
    let Ok(releases) = crate::admin_modules::fetch_releases(false).await else { return none() };
    let Some(candidate) = pick(&releases, &channel) else { return none() };
    if candidate.version <= current {
        return none();
    }
    let Some(latest) = latest_json(&candidate.manifest_url).await else { return none() };
    match platform_manifest(&latest, &candidate, &target, &arch) {
        Some(body) => Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()),
        None => none(),
    }
}

static LATEST: Mutex<Option<HashMap<String, (std::time::Instant, Option<Value>)>>> = Mutex::new(None);

/// The newest release for a channel, remembered for 5 minutes whether GitHub
/// answered or not: every app asks for desktop-status every 30 seconds.
async fn latest_for(channel: &str) -> Option<Value> {
    if cfg!(test) {
        return None;
    }
    if let Some((at, value)) = LATEST.lock().unwrap().get_or_insert_with(HashMap::new).get(channel) {
        if at.elapsed() < Duration::from_secs(300) {
            return value.clone();
        }
    }
    let value = match crate::admin_modules::fetch_releases(false).await {
        Ok(releases) => pick(&releases, channel).map(|c| json!({"version": c.version.to_string(), "notes": c.notes, "publishedAt": c.published_at})),
        Err(_) => None,
    };
    LATEST.lock().unwrap().get_or_insert_with(HashMap::new).insert(channel.to_owned(), (std::time::Instant::now(), value.clone()));
    value
}

/// What `desktop-status` tells the app about updates. Never fails: when
/// GitHub is unreachable there is simply no `latest`.
pub async fn status(s: &AppState) -> Value {
    let updates = setting(s, "updates").await;
    let channel = channel(s, None).await;
    let stable = latest_for("stable").await;
    let beta = latest_for("beta").await;
    let latest = if channel == "beta" { beta.clone() } else { stable.clone() };
    json!({
        "channel": channel,
        "minimumVersion": updates["minimumVersion"].as_str().unwrap_or_default(),
        "latest": latest,
        // Apps follow the channel their user chose, which may not be the default.
        "latestByChannel": {"stable": stable, "beta": beta},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, channel: &str, draft: bool) -> Value {
        json!({"tag": tag, "channel": channel, "draft": draft, "changelog": format!("notes {tag}"), "publishedAt": "2026-12-08T00:00:00Z",
            "assets": [{"name": "latest.json", "url": format!("https://example.invalid/{tag}/latest.json")}]})
    }

    #[test]
    fn each_channel_gets_its_newest_release() {
        let releases = json!({"releases": [
            release("v0.2.0", "stable", false),
            release("v0.3.0-beta.1", "beta", false),
            release("v0.4.0", "stable", true),
            release("not-a-version", "stable", false),
        ]});
        assert_eq!(pick(&releases, "stable").unwrap().version.to_string(), "0.2.0");
        assert_eq!(pick(&releases, "beta").unwrap().version.to_string(), "0.3.0-beta.1");
        assert!(pick(&json!({"releases": []}), "stable").is_none());
    }

    #[test]
    fn a_prerelease_tag_marked_stable_stays_off_stable() {
        let releases = json!({"releases": [release("v0.2.0", "stable", false), release("v0.3.0-rc.1", "stable", false)]});
        assert_eq!(pick(&releases, "stable").unwrap().version.to_string(), "0.2.0");
    }

    #[test]
    fn the_manifest_matches_the_platform() {
        let candidate = pick(&json!({"releases": [release("v0.2.0", "stable", false)]}), "stable").unwrap();
        let latest = json!({"pub_date": "2026-12-08T00:00:00Z", "platforms": {
            "windows-x86_64": {"url": "https://example.invalid/setup.exe", "signature": "sig"},
            "darwin-universal": {"url": "https://example.invalid/app.tar.gz", "signature": "sig2"},
            "linux-x86_64": {"url": "http://insecure.invalid/a", "signature": "sig3"},
        }});
        let win = platform_manifest(&latest, &candidate, "windows", "x86_64").unwrap();
        assert_eq!((win["version"].as_str(), win["url"].as_str()), (Some("0.2.0"), Some("https://example.invalid/setup.exe")));
        assert_eq!(platform_manifest(&latest, &candidate, "darwin", "aarch64").unwrap()["signature"], "sig2");
        assert!(platform_manifest(&latest, &candidate, "linux", "x86_64").is_none(), "plain http is refused");
        assert!(platform_manifest(&latest, &candidate, "windows", "aarch64").is_none());
    }

    #[test]
    fn only_a_real_install_id_is_kept() {
        let mut headers = HeaderMap::new();
        assert_eq!(install_id(&headers), None);
        headers.insert("x-r9-install", "not-an-id".parse().unwrap());
        assert_eq!(install_id(&headers), None);
        headers.insert("x-r9-install", "6F9619FF-8B86-4D11-B42D-00C04FC964FF".parse().unwrap());
        assert_eq!(install_id(&headers).as_deref(), Some("6f9619ff-8b86-4d11-b42d-00c04fc964ff"));
    }

    #[test]
    fn delivery_names_each_channels_version() {
        let releases = json!({"releases": [release("v0.2.0", "stable", false), release("v0.2.1-beta.3", "beta", false)]});
        let d = delivery(&releases);
        assert_eq!(d["stable"]["version"], "0.2.0");
        assert_eq!(d["beta"]["version"], "0.2.1-beta.3");
        assert!(delivery(&json!({"releases": []}))["beta"].is_null());
    }

    #[test]
    fn only_a_set_minimum_blocks() {
        assert!(below_minimum("0.1.0", "0.2.0"));
        assert!(!below_minimum("0.2.0", "0.2.0"));
        assert!(!below_minimum("0.1.0", ""));
        assert!(below_minimum("0.2.0-beta.1", "0.2.0"));
    }
}


// ---------------------------------------------------------- anti-tamper

/// One short, printable field, length-bounded, for a tamper report.
fn field(value: &str, max: usize) -> String {
    value.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

#[derive(Deserialize)]
pub struct TamperReport {
    kind: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    os: String,
}

/// `POST /v1/desktop/tamper`: the desktop app reports that a debugger is
/// attached or a known reverse-engineering tool is running. Best effort, no
/// account needed; the row carries only the install id, version, OS, kind, the
/// keyed IP hash (never the raw IP) and the coarse country. Shown on the
/// Admin's App Integrity page.
pub async fn tamper(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<TamperReport>,
) -> ApiResult<StatusCode> {
    let kind = field(&input.kind, 64);
    if kind.is_empty() {
        return Ok(StatusCode::NO_CONTENT);
    }
    let Some(install) = install_id(&headers) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let info = crate::vps_auth::client_info(&s, &headers);
    let country: String = headers
        .get("cf-ipcountry")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let now = crate::routes::now();
    sqlx::query(
        "INSERT INTO tamper_events(id,install_id,version,os,kind,ip_hash,country,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(install)
    .bind(field(&input.version, 32))
    .bind(field(&input.os, 16))
    .bind(kind)
    .bind(info.ip_hash)
    .bind(country)
    .bind(now)
    .execute(&s.db)
    .await?;
    // Keep the table small: events older than 180 days are gone.
    sqlx::query("DELETE FROM tamper_events WHERE created_at < $1")
        .bind(now - 180 * 86_400_000)
        .execute(&s.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /v1/admin/integrity`: recent tamper events and a per-kind summary over
/// the last 30 days, for the Admin's App Integrity page.
pub async fn integrity(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    use sqlx::Row;
    let since = crate::routes::now() - 30 * 86_400_000;
    let rows = sqlx::query(
        "SELECT id,install_id,version,os,kind,ip_hash,country,created_at FROM tamper_events ORDER BY created_at DESC LIMIT 500",
    )
    .fetch_all(&s.db)
    .await?;
    let events: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "installId": r.get::<Option<String>, _>("install_id"),
                "version": r.get::<Option<String>, _>("version"),
                "os": r.get::<Option<String>, _>("os"),
                "kind": r.get::<String, _>("kind"),
                "ipHash": r.get::<Option<String>, _>("ip_hash"),
                "country": r.get::<Option<String>, _>("country"),
                "at": r.get::<i64, _>("created_at"),
            })
        })
        .collect();
    let summary = sqlx::query(
        "SELECT kind,COUNT(*) AS n,COUNT(DISTINCT install_id) AS installs,MAX(created_at) AS last FROM tamper_events WHERE created_at>=$1 GROUP BY kind ORDER BY n DESC",
    )
    .bind(since)
    .fetch_all(&s.db)
    .await?;
    let kinds: Vec<Value> = summary
        .iter()
        .map(|r| {
            json!({
                "kind": r.get::<String, _>("kind"),
                "count": r.get::<i64, _>("n"),
                "installs": r.get::<i64, _>("installs"),
                "last": r.get::<Option<i64>, _>("last"),
            })
        })
        .collect();
    Ok(Json(json!({"events": events, "kinds": kinds})))
}
