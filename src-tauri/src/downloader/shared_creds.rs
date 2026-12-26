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

fn server_url() -> String {
    let base = option_env!("R9_API_URL")
        .or(option_env!("SAMPLEVAULT_API_URL"))
        .unwrap_or("http://127.0.0.1:8787");
    format!("{}/v1/dl/creds", base.trim_end_matches('/'))
}

pub async fn fetch_and_merge(local: &StreamingCredentials) -> Result<StreamingCredentials> {
    let url = server_url();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;

    let resp: ServerCreds = client
        .get(&url)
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
