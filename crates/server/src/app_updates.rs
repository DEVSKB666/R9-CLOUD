//! Desktop updates. The app asks this server first (the GitHub `latest.json`
//! stays as a fallback): the server picks the release for the user's channel
//! (stable, or beta which also sees prereleases) from the releases the Admin
//! manages, and says when a version is too old to keep running.
//!
//! Signatures are made by the release workflow (minisign) and only passed
//! along here; the server holds no signing key.

use crate::{admin_modules::setting, error::ApiResult, AppState};
use axum::{
    extract::{Path, Query, State},
    http::{header, StatusCode},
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

#[derive(Deserialize)]
pub struct UpdateQuery {
    channel: Option<String>,
}

/// `GET /v1/desktop/update/{target}/{arch}/{current}`: the Tauri updater
/// endpoint. 204 when the app is up to date or nothing fits its platform.
pub async fn manifest(
    State(s): State<AppState>,
    Path((target, arch, current)): Path<(String, String, String)>,
    Query(q): Query<UpdateQuery>,
) -> ApiResult<Response> {
    let none = || Ok(StatusCode::NO_CONTENT.into_response());
    let Some(current) = version_of(&current) else { return none() };
    let channel = channel(&s, q.channel.as_deref()).await;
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
    let latest = latest_for(&channel).await;
    json!({
        "channel": channel,
        "minimumVersion": updates["minimumVersion"].as_str().unwrap_or_default(),
        "latest": latest,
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
    fn only_a_set_minimum_blocks() {
        assert!(below_minimum("0.1.0", "0.2.0"));
        assert!(!below_minimum("0.2.0", "0.2.0"));
        assert!(!below_minimum("0.1.0", ""));
        assert!(below_minimum("0.2.0-beta.1", "0.2.0"));
    }
}
