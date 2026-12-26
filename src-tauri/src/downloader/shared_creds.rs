use crate::downloader::credentials::StreamingCredentials;
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct ServerCreds {
    #[serde(default)]
    deezer_arl: Option<String>,
    #[serde(default)]
    tidal_access_token: Option<String>,
    #[serde(default)]
    tidal_refresh_token: Option<String>,
    #[serde(default)]
    tidal_user_id: Option<String>,
    #[serde(default)]
    tidal_country_code: Option<String>,
    #[serde(default)]
    tidal_token_expiry: Option<i64>,
    #[serde(default)]
    qobuz_token: Option<String>,
    #[serde(default)]
    qobuz_app_id: Option<String>,
    #[serde(default)]
    qobuz_app_secret: Option<String>,
}

const PRODUCTION_URL: &str = "https://samplevault-api.r9clubradio.com/v1/dl/creds";
const LOG_URL: &str = "https://samplevault-api.r9clubradio.com/v1/dl/log";

pub async fn fetch_and_merge(
    local: &StreamingCredentials,
    access_token: Option<&str>,
) -> Result<StreamingCredentials> {
    let token = access_token.context("Sign in required to fetch download credentials")?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;

    let resp: ServerCreds = client
        .get(PRODUCTION_URL)
        .bearer_auth(token)
        .send()
        .await
        .context("fetch shared credentials")?
        .error_for_status()
        .context("server credentials response")?
        .json()
        .await
        .context("parse shared credentials")?;

    Ok(StreamingCredentials {
        deezer_arl: if local.has_deezer() {
            local.deezer_arl.clone()
        } else {
            resp.deezer_arl.unwrap_or_default()
        },
        tidal_access_token: if local.has_tidal() {
            local.tidal_access_token.clone()
        } else {
            resp.tidal_access_token.unwrap_or_default()
        },
        tidal_refresh_token: if local.has_tidal() {
            local.tidal_refresh_token.clone()
        } else {
            resp.tidal_refresh_token.unwrap_or_default()
        },
        tidal_user_id: if local.has_tidal() {
            local.tidal_user_id.clone()
        } else {
            resp.tidal_user_id.unwrap_or_default()
        },
        tidal_country_code: if local.has_tidal() {
            local.tidal_country_code.clone()
        } else {
            resp.tidal_country_code.unwrap_or_default()
        },
        tidal_token_expiry: if local.has_tidal() {
            local.tidal_token_expiry
        } else {
            resp.tidal_token_expiry.unwrap_or_default()
        },
        qobuz_token: if local.has_qobuz() {
            local.qobuz_token.clone()
        } else {
            resp.qobuz_token.unwrap_or_default()
        },
        qobuz_app_id: if !local.qobuz_app_id.is_empty() {
            local.qobuz_app_id.clone()
        } else {
            resp.qobuz_app_id.unwrap_or_default()
        },
        qobuz_app_secret: if !local.qobuz_app_secret.is_empty() {
            local.qobuz_app_secret.clone()
        } else {
            resp.qobuz_app_secret.unwrap_or_default()
        },
    })
}

/// Report a download start to the server.
pub async fn log_download_start(
    access_token: &str,
    track_title: &str,
    artist: &str,
    service: &str,
    quality: &str,
    source_url: &str,
) -> Result<i64> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let resp: serde_json::Value = client
        .post(LOG_URL)
        .bearer_auth(access_token)
        .json(&serde_json::json!({
            "track_title": track_title,
            "artist": artist,
            "service": service,
            "quality": quality,
            "source_url": source_url,
        }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(resp["id"].as_i64().unwrap_or(0))
}

/// Update download log status (completed/failed).
pub async fn log_download_update(
    access_token: &str,
    log_id: i64,
    status: &str,
    error_message: &str,
    file_format: &str,
    file_size_bytes: i64,
    duration_ms: i64,
) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    client
        .put(LOG_URL)
        .bearer_auth(access_token)
        .json(&serde_json::json!({
            "id": log_id,
            "status": status,
            "error_message": error_message,
            "file_format": file_format,
            "file_size_bytes": file_size_bytes,
            "duration_ms": duration_ms,
        }))
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}
