use crate::State;
use anyhow::{ensure, Context, Result};
use r9_cloud_library::Settings;
use serde_json::{json, Value};
use std::time::Duration;

// macOS keeps secrets in a file (see `file_store`), so these name the Keychain
// service only on the other platforms.
#[cfg_attr(target_os = "macos", allow(dead_code))]
const SERVICE: &str = "com.r9clubradio.r9cloud";
/// Where secrets were kept before the R9 CLOUD rename.
#[cfg_attr(target_os = "macos", allow(dead_code))]
const LEGACY_SERVICE: &str = "studio.samplevault.desktop";
const AUTH_UNAVAILABLE: &str = "Cloud sign-in is temporarily unavailable. Try again later.";
// Reuse a validated session in RAM; repeated playback must not query Keychain twice.
// A generation prevents an outstanding lookup from repopulating after sign-out/login.
#[derive(Default)]
struct SessionCache {
    generation: u64,
    token: Option<(String, i64, std::time::Instant)>,
    scope: String,
}
impl SessionCache {
    fn read(&self) -> Option<String> {
        self.token.as_ref().filter(|(_, expiry, at)|
            *expiry > chrono::Utc::now().timestamp() && at.elapsed() < Duration::from_secs(30)
        ).map(|(token, _, _)| token.clone())
    }
    fn read_for(&self, scope: &str) -> Option<String> {
        (self.scope == scope).then(|| self.read()).flatten()
    }
    fn remember_for(&mut self, generation: u64, scope: String, token: String, expiry: i64) {
        if self.generation == generation {
            self.scope = scope;
            self.remember(generation, token, expiry);
        }
    }
    fn invalidate(&mut self) { self.generation = self.generation.wrapping_add(1); self.token = None; }
    fn remember(&mut self, generation: u64, token: String, expiry: i64) {
        if self.generation == generation { self.token = Some((token, expiry, std::time::Instant::now())); }
    }
}
fn session_cache() -> &'static std::sync::Mutex<SessionCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<SessionCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}
// macOS: keep the tokens in the app's own data folder, not the login Keychain.
// An unsigned/ad-hoc app triggers a "enter your keychain password" prompt on
// every launch (the ACL cannot anchor to a stable code signature), which looks
// unfinished. The file sits at 0600 in the app support folder; its contents are
// obfuscated with a per-machine key kept beside it. The 0600 permission is the
// real guard — this is a deliberate trade for no Keychain prompt, chosen because
// the app is not signed with an Apple Developer ID.
#[cfg(target_os = "macos")]
mod file_store {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::{Path, PathBuf};

    fn dir() -> PathBuf {
        if let Some(over) = std::env::var_os("R9_SECRETS_DIR") {
            return PathBuf::from(over);
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        home.join("Library/Application Support/com.r9clubradio.r9cloud")
    }

    fn write_private(path: &Path, bytes: &[u8]) {
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path) {
            let _ = f.write_all(bytes);
        }
    }

    /// A 32-byte key, created once and kept 0600 beside the store. Binds the data
    /// to this machine (a copied file is useless elsewhere); it is not a secret
    /// vault — the 0600 permission is.
    fn key() -> Vec<u8> {
        let path = dir().join("auth.key");
        if let Ok(bytes) = std::fs::read(&path) {
            if bytes.len() == 32 {
                return bytes;
            }
        }
        let mut k = Vec::with_capacity(32);
        k.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
        k.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
        write_private(&path, &k);
        k
    }

    /// SHA-256 keystream (CTR-style) XORed over the data — reversible with the key.
    fn crypt(key: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        let mut counter: u64 = 0;
        while out.len() < data.len() {
            let mut h = Sha256::new();
            h.update(key);
            h.update(counter.to_le_bytes());
            let block = h.finalize();
            for (b, d) in block.iter().zip(&data[out.len()..]) {
                out.push(b ^ d);
            }
            counter += 1;
        }
        out
    }

    fn load() -> BTreeMap<String, String> {
        let Ok(b64) = std::fs::read(dir().join("auth.dat")) else {
            return BTreeMap::new();
        };
        let Ok(enc) = base64::engine::general_purpose::STANDARD.decode(b64) else {
            return BTreeMap::new();
        };
        serde_json::from_slice(&crypt(&key(), &enc)).unwrap_or_default()
    }

    fn save(map: &BTreeMap<String, String>) {
        let plain = serde_json::to_vec(map).unwrap_or_default();
        let b64 = base64::engine::general_purpose::STANDARD.encode(crypt(&key(), &plain));
        write_private(&dir().join("auth.dat"), b64.as_bytes());
    }

    pub fn get(name: &str) -> Option<String> {
        load().get(name).cloned()
    }
    pub fn set(name: &str, value: &str) {
        let mut map = load();
        map.insert(name.to_string(), value.to_string());
        save(&map);
    }
    pub fn delete(name: &str) {
        let mut map = load();
        if map.remove(name).is_some() {
            save(&map);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::crypt;

        #[test]
        fn crypt_round_trips_and_hides_the_token() {
            let key = [7u8; 32];
            let plain = br#"{"access_token":"secret-xyz"}"#;
            let enc = crypt(&key, plain);
            assert_ne!(enc.as_slice(), &plain[..], "must not store plaintext");
            assert!(!enc.windows(6).any(|w| w == b"secret"), "token bytes must not appear");
            assert_eq!(crypt(&key, &enc), plain, "same key must decrypt back");
            assert_ne!(crypt(&[9u8; 32], &enc), plain, "a different key must not recover it");
        }
    }
}

pub fn secret_get(name: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        return file_store::get(name);
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(value) = keyring::Entry::new(SERVICE, name).ok().and_then(|e| e.get_password().ok()) {
            return Some(value);
        }
        // Signed in before the rename: move the secret to the new name so the
        // update does not sign anyone out.
        let legacy = keyring::Entry::new(LEGACY_SERVICE, name).ok()?;
        let value = legacy.get_password().ok()?;
        if keyring::Entry::new(SERVICE, name).and_then(|e| e.set_password(&value)).is_ok() {
            let _ = legacy.delete_credential();
        }
        Some(value)
    }
}
pub fn secret_set(name: &str, value: &str) -> Result<()> {
    session_cache().lock().unwrap().invalidate();
    #[cfg(target_os = "macos")]
    {
        file_store::set(name, value);
        return Ok(());
    }
    #[cfg(not(target_os = "macos"))]
    {
        keyring::Entry::new(SERVICE, name)?.set_password(value)?;
        Ok(())
    }
}
pub fn secret_delete(name: &str) {
    session_cache().lock().unwrap().invalidate();
    #[cfg(target_os = "macos")]
    {
        file_store::delete(name);
    }
    #[cfg(not(target_os = "macos"))]
    for service in [SERVICE, LEGACY_SERVICE] {
        if let Ok(entry) = keyring::Entry::new(service, name) {
            let _ = entry.delete_credential();
        }
    }
}
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("R9-CLOUD/",env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::none())
        // One warm HTTP/2 connection per host (CDN, API): keep it open between plays
        // so a click never pays DNS + TLS again (~100 ms measured).
        .pool_idle_timeout(Duration::from_secs(600))
        .http2_keep_alive_interval(Duration::from_secs(30))
        .http2_keep_alive_timeout(Duration::from_secs(10))
        .http2_keep_alive_while_idle(true)
        .tcp_keepalive(Duration::from_secs(60))
        .build()
        .expect("HTTP client")
}
pub(crate) fn owner_pilot() -> bool {
    cfg!(all(dev, debug_assertions))
        && r9_cloud_library::env::var_os("OWNER_PILOT").is_some_and(|value| value == "1")
}

pub(crate) fn valid_media_origin(url: &url::Url) -> bool {
    let production = url.scheme() == "https" && url.host_str() == Some("cloud.r9clubradio.com")
        && url.port_or_known_default() == Some(443);
    let pilot = owner_pilot() && url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(18788);
    (production || pilot) && url.username().is_empty() && url.password().is_none()
        && url.fragment().is_none()
}

fn is_loopback_http(url: &url::Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// Release builds always talk to the HTTPS API they were built for. Older installs
/// saved the development default (`http://127.0.0.1:8787`); move them over once.
pub fn migrate_release_api_url(library: &r9_cloud_library::Library) -> Result<()> {
    if cfg!(debug_assertions) {
        return Ok(());
    }
    let mut settings = library.settings()?;
    let default = Settings::default().api_url;
    let saved_loopback = url::Url::parse(&settings.api_url).map_or(true, |url| is_loopback_http(&url));
    if saved_loopback && default.starts_with("https://") && settings.api_url != default {
        settings.api_url = default;
        library.save_settings(&settings)?;
    }
    Ok(())
}

pub fn api_url(settings: &Settings, path: &str) -> Result<url::Url> {
    let base = url::Url::parse(&settings.api_url).context("Set a valid API URL in Settings")?;
    ensure!(
        base.scheme() == "https" || (cfg!(debug_assertions) && is_loopback_http(&base)),
        "API connections must use HTTPS, except local development"
    );
    ensure!(
        base.username().is_empty() && base.password().is_none(),
        "Credentials cannot be embedded in the API URL"
    );
    ensure!(
        path.starts_with("/v1/")
            && !path.contains("..")
            && !path.contains('\\')
            && !path.contains("#")
            && !path.chars().any(char::is_control),
        "Invalid API route"
    );
    let url = base.join(path)?;
    ensure!(
        url.origin() == base.origin(),
        "API request escaped its configured origin"
    );
    Ok(url)
}
#[derive(Debug)]
pub(crate) struct HttpFailure {
    pub status: reqwest::StatusCode,
    code: Option<String>,
    message: String,
}

impl HttpFailure {
    fn from_body(status: reqwest::StatusCode, value: &Value) -> Self {
        const EGRESS_QUOTA: &str = "exceed_egress_quota";
        let code = value["code"].as_str();
        let error = value["error"].as_str();
        let message = value["message"].as_str();
        if status == reqwest::StatusCode::PAYMENT_REQUIRED {
            let quota_exceeded = code == Some(EGRESS_QUOTA)
                || [message, error]
                    .into_iter()
                    .flatten()
                    .any(|text| text.contains(EGRESS_QUOTA));
            return Self {
                status,
                code: if quota_exceeded {
                    Some(EGRESS_QUOTA.to_owned())
                } else {
                    code.map(str::to_owned)
                },
                message: if quota_exceeded {
                    "Cloud sign-in is paused because the Supabase data transfer quota was exceeded."
                } else {
                    "Supabase has restricted this workspace. Contact the workspace Owner."
                }.into(),
            };
        }
        Self {
            status,
            code: code.map(str::to_owned),
            message: error.unwrap_or("Request failed").into(),
        }
    }

    pub fn code_is(&self, code: &str) -> bool {
        self.code.as_deref() == Some(code)
    }
}

impl std::fmt::Display for HttpFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpFailure {}

pub async fn response(mut response: reqwest::Response) -> Result<Value> {
    use std::io::Read;
    const MAX_JSON: usize = 16 * 1024 * 1024;
    let status = response.status();
    let gzip = response.headers().get(reqwest::header::CONTENT_ENCODING).is_some_and(|header| header == "gzip");
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= MAX_JSON,
            "Server response is too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    if gzip {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(bytes.as_slice()).take(MAX_JSON as u64 + 1)
            .read_to_end(&mut decoded).context("Invalid compressed catalog response")?;
        ensure!(decoded.len() <= MAX_JSON, "Server response is too large");
        bytes = decoded;
    }
    let value: Value = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({"error":format!("Server returned HTTP {}",status.as_u16())}));
    if !status.is_success() {
        return Err(HttpFailure::from_body(status, &value).into());
    }
    Ok(value)
}
pub async fn request(
    state: &State,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<Value> {
    ensure!(
        ["GET", "POST", "PUT", "PATCH"].contains(&method),
        "Unsupported API method"
    );
    let settings = state.library.settings()?;
    let url = api_url(&settings, path)?;
    if method == "GET" && path == "/v1/desktop-status" {
        return response(state.http.get(url).timeout(Duration::from_secs(8)).send().await?).await;
    }
    let mut req = state
        .http
        .request(reqwest::Method::from_bytes(method.as_bytes())?, url);
    if method=="GET" && path=="/v1/admin/sources/progress" {req=req.timeout(Duration::from_secs(15));}
    // Previews and file lists are open to guests: a session that cannot be
    // read or renewed right now must not stop them.
    let public = path == "/v1/previews/lookup" || path.starts_with("/v1/catalog/assets?");
    let token = match access_token(&settings, &state.http).await {
        Err(error) if public => {
            tracing::debug!(%error, "Session unavailable; continuing as a guest");
            None
        }
        token => token?,
    };
    if let Some(token) = token {
        req = req.bearer_auth(token);
    }
    if let Some(body) = body {
        req = req.json(&body);
    }
    response(
        req.send()
            .await
            .context("Cannot reach the backend. Check the API URL and server status.")?,
    )
    .await
}
/// Download an authenticated binary GET straight to a file, streaming so there
/// is no in-memory size cap: a project archive can be large. Returns the byte
/// count written. Uses a dedicated client without the shared one's 300s request
/// timeout — a big project can take minutes.
pub async fn download_to_file(
    state: &State,
    path: &str,
    dest: &std::path::Path,
    max_bytes: u64,
) -> Result<u64> {
    use tokio::io::AsyncWriteExt;
    let settings = state.library.settings()?;
    let url = api_url(&settings, path)?;
    let http = reqwest::Client::builder()
        .user_agent(concat!("R9-CLOUD/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let mut req = http.get(url);
    if let Some(token) = access_token(&settings, &state.http).await? {
        req = req.bearer_auth(token);
    }
    let mut resp = req
        .send()
        .await
        .context("Cannot reach the backend. Check the API URL and server status.")?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&body)
            .unwrap_or_else(|_| json!({"error": format!("Server returned HTTP {}", status.as_u16())}));
        return Err(HttpFailure::from_body(status, &value).into());
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut file = tokio::fs::File::create(dest).await?;
    let mut total: u64 = 0;
    while let Some(chunk) = resp.chunk().await? {
        total += chunk.len() as u64;
        ensure!(total <= max_bytes, "Project is too large to download");
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(total)
}

pub(crate) fn auth_base(settings: &Settings) -> Result<String> {
    let url = url::Url::parse(&settings.supabase_url)
        .context("Cannot start sign-in. Ask the workspace Owner to check the connection.")?;
    ensure!(
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none(),
        "Supabase must use an HTTPS origin"
    );
    ensure!(
        !settings.supabase_anon_key.is_empty(),
        "Supabase public key is missing"
    );
    Ok(settings.supabase_url.trim_end_matches('/').into())
}
pub(crate) fn session_issuer(settings: &Settings) -> &str {
    if settings.vps_auth_issuer.is_empty() {
        settings.supabase_url.trim_end_matches('/')
    } else {
        &settings.vps_auth_issuer
    }
}

pub(crate) async fn auth_settings(state: &State) -> Result<Settings> {
    let mut settings = state.library.settings()?;
    let config = response(state.http
        .get(api_url(&settings, "/v1/auth/config")?)
        .timeout(Duration::from_secs(8)).send().await?).await?;
    let current = state.library.settings()?;
    ensure!(current.api_url == settings.api_url, "Connection settings changed. Please sign in again.");
    settings = current;
    if config["provider"] == "vps-google" {
        let issuer = url::Url::parse(config["issuer"].as_str().context("Missing session issuer")?)?;
        let api = api_url(&settings, "/v1/me")?;
        ensure!(
            (issuer.scheme() == "https" || issuer.origin() == api.origin())
                && (issuer.origin() == api.origin() || api.scheme() == "http")
                && issuer.path() == "/" && issuer.query().is_none() && issuer.fragment().is_none()
                && issuer.username().is_empty() && issuer.password().is_none(),
            "Invalid session issuer"
        );
        settings.vps_auth_issuer = issuer.origin().ascii_serialization();
        settings.supabase_url.clear();
        settings.supabase_anon_key.clear();
    } else {
        settings.vps_auth_issuer.clear();
        settings.supabase_url = config["supabaseUrl"].as_str().unwrap_or_default().into();
        settings.supabase_anon_key = config["publicKey"].as_str().unwrap_or_default().into();
        auth_base(&settings)?;
    }
    state.library.save_settings(&settings)?;
    Ok(settings)
}

async fn refresh_tokens(settings: &Settings, http: &reqwest::Client, refresh: &str) -> Result<Value> {
    let request = if settings.vps_auth_issuer.is_empty() {
        let base = auth_base(settings)?;
        http.post(format!("{base}/auth/v1/token?grant_type=refresh_token"))
            .header("apikey", &settings.supabase_anon_key)
    } else {
        http.post(api_url(settings, "/v1/auth/session/refresh")?)
    };
    response(request.json(&json!({"refresh_token":refresh}))
        .timeout(Duration::from_secs(15)).send().await?).await
}

pub(crate) async fn check_auth_health(
    http: &reqwest::Client,
    base: &str,
    public_key: &str,
) -> Result<()> {
    let health = http
        .get(format!("{base}/auth/v1/health"))
        .header("apikey", public_key)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .context("Cannot reach the cloud sign-in service. Check your connection and try again.")?;
    match health.status() {
        reqwest::StatusCode::PAYMENT_REQUIRED => response(health).await.map(|_| ()),
        status if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS => {
            anyhow::bail!(AUTH_UNAVAILABLE)
        }
        // Some installations do not expose a health route. Continue through OAuth there.
        _ => Ok(()),
    }
}

pub(crate) async fn verified_session(
    state: &State,
    settings: &Settings,
    tokens: &Value,
) -> Result<Value> {
    let current = state.library.settings()?;
    ensure!(
        session_issuer(&current) == session_issuer(settings) && current.api_url == settings.api_url,
        "Connection settings changed. Please sign in again."
    );
    let access = tokens["access_token"]
        .as_str()
        .context("Sign-in returned no session")?;
    let response = state
        .http
        .get(api_url(settings, "/v1/me")?)
        .bearer_auth(access)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .context("Cannot reach the backend. Check the API connection.")?;
    if response.status().is_server_error() {
        anyhow::bail!(AUTH_UNAVAILABLE);
    }
    let session = self::response(response).await?;
    ensure!(
        session["authenticated"] == true,
        "Backend did not verify the session"
    );
    save_tokens(settings, tokens).await?;
    Ok(session)
}

// Only development builds keep a dev session; release builds never call this.
#[cfg_attr(not(all(dev, debug_assertions)), allow(dead_code))]
pub fn uses_dev_session() -> bool {
    #[cfg(all(dev, debug_assertions))]
    return crate::dev_session::enabled();
    #[cfg(not(all(dev, debug_assertions)))]
    false
}

pub async fn save_tokens(_settings: &Settings, tokens: &Value) -> Result<()> {
    #[cfg(all(dev, debug_assertions))]
    if uses_dev_session() {
        use crate::dev_session::{self, DevSession};
        dev_session::save(DevSession::from_tokens(_settings, tokens)?, None).await?;
        return Ok(());
    }
    save_keychain_tokens(_settings, tokens)
}

fn session_scope(settings: &Settings) -> String {
    format!("{}|{}", settings.api_url.trim_end_matches('/'), session_issuer(settings))
}

fn save_keychain_tokens(settings: &Settings, tokens: &Value) -> Result<()> {
    let access = tokens
        .get("access_token")
        .and_then(Value::as_str)
        .context("Authentication returned no access token")?;
    secret_set("token_scope", &session_scope(settings))?;
    secret_set("access_token", access)?;
    if let Some(refresh) = tokens.get("refresh_token").and_then(Value::as_str) {
        secret_set("refresh_token", refresh)?;
    }
    let ttl = tokens
        .get("expires_in")
        .and_then(Value::as_i64)
        .unwrap_or(3600);
    secret_set(
        "token_expiry",
        &(chrono::Utc::now().timestamp() + ttl - 60).to_string(),
    )?;
    Ok(())
}

#[cfg(all(dev, debug_assertions))]
async fn dev_access_token(settings: &Settings, http: &reqwest::Client) -> Result<Option<String>> {
    use crate::dev_session::{self, DevSession};
    static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = REFRESH.lock().await;
    let snapshot = dev_session::read().await?;
    let Some(session) = snapshot.session.filter(|session| session.matches(settings)) else {
        return Ok(None);
    };
    if session.expires_at > chrono::Utc::now().timestamp() {
        return Ok(Some(session.access_token));
    }
    let Some(refresh) = session.refresh_token else {
        return Ok(None);
    };
    let tokens = refresh_tokens(settings, http, &refresh).await?;
    let session = DevSession::from_tokens(settings, &tokens)?;
    let access = session.access_token.clone();
    if dev_session::save(session, Some(&snapshot.revision)).await? {
        return Ok(Some(access));
    }
    // A sign-in or sign-out superseded this refresh.
    Ok(None)
}
/// The server no longer knows this session: only signing in again helps.
/// Anything else (offline, busy, rate limited) may pass by itself.
fn session_ended(error: &anyhow::Error) -> bool {
    error.downcast_ref::<HttpFailure>().is_some_and(|failure| {
        matches!(failure.status, reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::BAD_REQUEST)
    })
}

/// How long to leave the server alone after a renewal failed. Every request the
/// app makes needs a token, so without a pause each one would try again.
const RENEWAL_PAUSE: Duration = Duration::from_secs(20);
#[derive(Default)]
struct RenewalPause(Option<std::time::Instant>);
impl RenewalPause {
    fn active(&self, now: std::time::Instant) -> bool {
        self.0.is_some_and(|failed| now.duration_since(failed) < RENEWAL_PAUSE)
    }
}
static RENEWAL: std::sync::Mutex<RenewalPause> = std::sync::Mutex::new(RenewalPause(None));

#[cfg(test)]
tokio::task_local!{pub(crate) static FORBID_AUTH_LOOKUP:bool;}
pub async fn access_token(settings: &Settings, http: &reqwest::Client) -> Result<Option<String>> {
    #[cfg(test)]
    anyhow::ensure!(!FORBID_AUTH_LOOKUP.try_with(|v|*v).unwrap_or(false),"Public metadata must not consult session credentials");
    #[cfg(test)]
    if let Some(path)=r9_cloud_library::env::var_os("TEST_SESSION_FILE"){
        let path=std::path::PathBuf::from(path);
        ensure!(!path.is_symlink()&&path.is_file(),"Invalid private test session path");
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;ensure!(std::fs::metadata(&path)?.permissions().mode()&0o077==0,"Test session must be private");}
        let value:Value=serde_json::from_slice(&std::fs::read(path)?)?;
        return Ok(Some(value["access_token"].as_str().context("Missing test session")?.into()));
    }
    #[cfg(all(dev, debug_assertions))]
    if uses_dev_session() {
        return dev_access_token(settings, http).await;
    }
    let scope = session_scope(settings);
    if let Some(token) = session_cache().lock().unwrap().read_for(&scope) { return Ok(Some(token)); }
    // Keychain may display a system prompt. Never block the network/runtime threads,
    // and allow only one outstanding OS lookup even if a timed-out future is dropped.
    static GATE:std::sync::OnceLock<std::sync::Arc<tokio::sync::Mutex<()>>>=std::sync::OnceLock::new();
    let gate=GATE.get_or_init(Default::default).clone();
    let permit=tokio::time::timeout(Duration::from_secs(2),gate.lock_owned()).await
        .context("ปลดล็อก macOS Keychain หรือเข้าสู่ระบบใหม่ แล้วลองฟังอีกครั้ง")?;
    // Another request may have populated RAM while this one waited for the gate.
    if let Some(token) = session_cache().lock().unwrap().read_for(&scope) { return Ok(Some(token)); }
    let generation = session_cache().lock().unwrap().generation;
    let vps = !settings.vps_auth_issuer.is_empty();
    let expected_scope = scope.clone();
    let lookup=tokio::task::spawn_blocking(move||{
        let stored_scope = secret_get("token_scope");
        let matches = stored_scope.as_deref().map_or(!vps, |stored| stored == expected_scope);
        let token = if matches { secret_get("access_token") } else { None };
        let expiry=secret_get("token_expiry").and_then(|s|s.parse::<i64>().ok()).unwrap_or(0);
        let refresh=if token.is_some()&&expiry<=chrono::Utc::now().timestamp(){secret_get("refresh_token")}else{None};
        (token,expiry,refresh,permit)
    });
    let (token,expiry,refresh,permit)=tokio::time::timeout(Duration::from_secs(10),lookup).await
        .context("ปลดล็อก macOS Keychain หรือเข้าสู่ระบบใหม่ แล้วลองฟังอีกครั้ง")??;
    let Some(token)=token else{return Ok(None)};
    if expiry>chrono::Utc::now().timestamp(){
        session_cache().lock().unwrap().remember_for(generation, scope, token.clone(), expiry);
        return Ok(Some(token));
    }
    let Some(refresh)=refresh else{
        tokio::time::timeout(Duration::from_secs(10),tokio::task::spawn_blocking(move||{let _permit=permit;clear_keychain();})).await.context("Unlock Keychain and try again")??;
        return Ok(None)
    };
    let renewal = || RENEWAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    ensure!(!renewal().active(std::time::Instant::now()), AUTH_UNAVAILABLE);
    let tokens = match refresh_tokens(settings, http, &refresh).await {
        Ok(tokens) => tokens,
        Err(error) if session_ended(&error) => {
            tracing::info!("The saved session has ended; sign in again");
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                // A sign-in may have finished meanwhile: remove only this session.
                if secret_get("refresh_token").as_deref() == Some(refresh.as_str()) {
                    clear_keychain();
                }
            }).await?;
            return Ok(None);
        }
        Err(error) => {
            renewal().0 = Some(std::time::Instant::now());
            return Err(error);
        }
    };
    renewal().0 = None;
    let access=tokens["access_token"].as_str().context("Missing refreshed session")?.to_owned();
    let settings = settings.clone();
    tokio::time::timeout(Duration::from_secs(10),tokio::task::spawn_blocking(move||{let _permit=permit;save_keychain_tokens(&settings,&tokens)})).await.context("Unlock Keychain and try again")???;
    Ok(Some(access))
}
pub async fn sign_out(state: &State) -> Result<()> {
    let settings = state.library.settings()?;
    #[cfg(all(dev, debug_assertions))]
    if uses_dev_session() {
        let refresh = crate::dev_session::read().await?.session
            .filter(|session| session.matches(&settings))
            .and_then(|session| session.refresh_token);
        crate::dev_session::clear().await?;
        return revoke_session(state, &settings, refresh).await;
    }
    let scope = session_scope(&settings);
    let refresh = tokio::task::spawn_blocking(move || {
        let refresh = if secret_get("token_scope").as_deref() == Some(&scope) {
            secret_get("refresh_token")
        } else { None };
        clear_keychain();
        refresh
    }).await?;
    revoke_session(state, &settings, refresh).await
}

async fn revoke_session(state: &State, settings: &Settings, refresh: Option<String>) -> Result<()> {
    if let Some(refresh) = refresh.filter(|_| !settings.vps_auth_issuer.is_empty()) {
        state.http.post(api_url(settings, "/v1/auth/session/revoke")?)
            .json(&json!({"refresh_token":refresh}))
            .timeout(Duration::from_secs(5)).send().await?.error_for_status()?;
    }
    Ok(())
}

fn clear_keychain() {
    for key in ["access_token", "refresh_token", "token_expiry", "token_scope"] {
        secret_delete(key);
    }
}
pub async fn session(state: &State) -> Result<Value> {
    let settings = state.library.settings()?;
    let session=async{
        let Some(token)=access_token(&settings,&state.http).await? else{return Ok(None)};
        let response=state.http.get(api_url(&settings,"/v1/me")?).bearer_auth(token).timeout(Duration::from_secs(15)).send().await.context("Cannot reach the backend. Check the API connection.")?;
        Ok::<_,anyhow::Error>(Some(self::response(response).await?))
    }.await;
    match session {
        Ok(None)=>Ok(json!({"authenticated":false,"isOwner":false,"role":"guest","credits":0})),
        Ok(Some(value)) => Ok(value),
        Err(error) => Ok(
            json!({"authenticated":false,"isOwner":false,"role":"guest","credits":0,"error":error.to_string(),"authConfigured":!session_issuer(&settings).is_empty()}),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn auth_health_reports_egress_restriction_from_provider_message() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            socket.read(&mut [0; 2048]).await.unwrap();
            let body = r#"{"message":"Service restricted: exceed_egress_quota"}"#;
            let response = format!(
                "HTTP/1.1 402 Payment Required\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        let error = check_auth_health(&client(), &format!("http://{address}"), "public-key")
            .await
            .unwrap_err();
        let failure = error.downcast_ref::<HttpFailure>().unwrap();
        assert!(failure.code_is("exceed_egress_quota"));
        assert_eq!(
            error.to_string(),
            "Cloud sign-in is paused because the Supabase data transfer quota was exceeded."
        );
        server.await.unwrap();
    }

    #[test]
    fn only_a_refused_session_is_forgotten_and_other_failures_pause() {
        let failure = |status| anyhow::Error::from(HttpFailure { status, code: None, message: String::new() });
        assert!(session_ended(&failure(reqwest::StatusCode::UNAUTHORIZED)));
        assert!(!session_ended(&failure(reqwest::StatusCode::TOO_MANY_REQUESTS)));
        assert!(!session_ended(&failure(reqwest::StatusCode::BAD_GATEWAY)));
        assert!(!session_ended(&anyhow::anyhow!("offline")));
        let now = std::time::Instant::now();
        assert!(!RenewalPause::default().active(now));
        assert!(RenewalPause(Some(now)).active(now + Duration::from_secs(5)));
        assert!(!RenewalPause(Some(now)).active(now + RENEWAL_PAUSE));
    }

    #[test]
    fn logout_prevents_late_lookup_from_restoring_old_session() {
        let mut cache = SessionCache::default();
        let generation = cache.generation;
        cache.invalidate();
        cache.remember(generation, "old".into(), i64::MAX);
        assert!(cache.read().is_none());
        cache.remember(cache.generation, "new".into(), i64::MAX);
        assert_eq!(cache.read().as_deref(), Some("new"));
        cache.invalidate();
        assert!(cache.read().is_none());
    }
    #[test]
    fn expired_tokens_and_old_snapshots_never_skip_keychain() {
        let mut cache = SessionCache::default();
        cache.remember(0, "expired".into(), 0);
        assert!(cache.read().is_none());
        cache.token = Some(("stale".into(), i64::MAX, std::time::Instant::now()-Duration::from_secs(31)));
        assert!(cache.read().is_none());
    }
}
