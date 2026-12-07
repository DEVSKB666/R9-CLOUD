//! Memory-only auth state owned by `npm run desktop`, across native rebuilds.
use anyhow::{ensure, Context, Result};
use reqwest::{Client, Method, StatusCode};
use r9_cloud_library::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{sync::OnceLock, time::Duration};

const URL: &str = "DEV_SESSION_URL";
const SECRET: &str = "DEV_SESSION_SECRET";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSession {
    api: String,
    issuer: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: i64,
}

impl DevSession {
    pub fn from_tokens(settings: &Settings, tokens: &Value) -> Result<Self> {
        let access_token = tokens["access_token"]
            .as_str()
            .filter(|token| !token.is_empty())
            .context("Authentication returned no access token")?
            .to_owned();
        let ttl = tokens["expires_in"].as_i64().unwrap_or(3600);
        Ok(Self {
            api: settings.api_url.trim_end_matches('/').into(),
            issuer: crate::remote::session_issuer(settings).into(),
            access_token,
            refresh_token: tokens["refresh_token"].as_str().map(str::to_owned),
            expires_at: chrono::Utc::now()
                .timestamp()
                .saturating_add(ttl)
                .saturating_sub(60),
        })
    }

    pub fn matches(&self, settings: &Settings) -> bool {
        self.api == settings.api_url.trim_end_matches('/')
            && self.issuer == crate::remote::session_issuer(settings)
    }
}

#[derive(Deserialize)]
pub struct Snapshot {
    pub revision: String,
    pub session: Option<DevSession>,
}

pub fn enabled() -> bool {
    r9_cloud_library::env::var_os(URL).is_some() || r9_cloud_library::env::var_os(SECRET).is_some()
}

fn request(method: Method) -> Result<reqwest::RequestBuilder> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    let start_hint = "Open R9 CLOUD with npm run desktop to restore the dev session";
    let url = url::Url::parse(&r9_cloud_library::env::var(URL).context(start_hint)?).context(start_hint)?;
    ensure!(
        url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.port().is_some()
            && url.path() == "/session"
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Invalid development session endpoint"
    );
    let secret = r9_cloud_library::env::var(SECRET).context(start_hint)?;
    ensure!(
        secret.len() == 64 && secret.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "Invalid development session credential"
    );
    let client = CLIENT.get_or_init(|| {
        Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(2))
            .build()
            .expect("loopback session HTTP client")
    });
    Ok(client.request(method, url).bearer_auth(secret))
}

pub async fn read() -> Result<Snapshot> {
    let response = request(Method::GET)?
        .send()
        .await
        .context("Dev session unavailable")?;
    ensure!(
        response.status() == StatusCode::OK,
        "Dev session unavailable"
    );
    let snapshot = response
        .json()
        .await
        .context("Invalid dev session response")?;
    static CONNECTED: std::sync::Once = std::sync::Once::new();
    CONNECTED.call_once(|| tracing::info!("Development session broker connected"));
    Ok(snapshot)
}

pub async fn save(session: DevSession, expected_revision: Option<&str>) -> Result<bool> {
    let status = request(Method::PUT)?
        .json(&json!({"session": session, "expectedRevision": expected_revision}))
        .send()
        .await
        .context("Dev session storage unavailable")?
        .status();
    if status == StatusCode::CONFLICT {
        return Ok(false);
    }
    ensure!(
        status == StatusCode::NO_CONTENT,
        "Could not save dev session"
    );
    Ok(true)
}

pub async fn clear() -> Result<()> {
    let status = request(Method::DELETE)?
        .send()
        .await
        .context("Dev session storage unavailable")?
        .status();
    ensure!(
        status == StatusCode::NO_CONTENT,
        "Could not clear dev session"
    );
    Ok(())
}
