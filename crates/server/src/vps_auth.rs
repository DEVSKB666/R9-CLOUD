//! Google OIDC for the VPS. Only R9 CLOUD session credentials leave the server.
use crate::{
    config::VpsAuth,
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::Redirect,
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use jsonwebtoken::{jwk::JwkSet, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{Any, Row, Transaction};
use std::time::Duration;
use url::Url;

const ACCESS_TTL: i64 = 300;
const SESSION_TTL: i64 = 30 * 24 * 60 * 60;
/// Admin Web sessions end after 12 hours regardless of refreshes.
pub(crate) const ADMIN_SESSION_TTL: i64 = 12 * 60 * 60;
pub(crate) const ADMIN_CLIENT: &str = "admin-web";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn credential() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}
pub(crate) fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn challenge(s: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(s.as_bytes()))
}
fn valid_credential(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}
fn config(state: &AppState) -> ApiResult<&VpsAuth> {
    state
        .config
        .vps_auth
        .as_ref()
        .ok_or_else(ApiError::not_found)
}
fn private_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    headers.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    headers
}
fn loopback(value: &str) -> ApiResult<Url> {
    let url = Url::parse(value).map_err(|_| ApiError::bad("Invalid sign-in callback"))?;
    let nonce = url.path().strip_prefix("/auth/callback/").unwrap_or("");
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || !url.port().is_some_and(|port| port >= 1024)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || nonce.len() != 32
        || !nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(ApiError::bad("Invalid sign-in callback"));
    }
    Ok(url)
}

/// Either the desktop loopback callback or the configured Admin Web callback
/// (exact match). Returns the URL and the client kind it belongs to.
fn redirect_target(s: &AppState, value: &str) -> ApiResult<(Url, &'static str)> {
    let admin = &s.config.admin_web_callback_url;
    if !admin.is_empty() && value == admin.as_str() {
        let url = Url::parse(value).map_err(|_| ApiError::bad("Invalid sign-in callback"))?;
        return Ok((url, ADMIN_CLIENT));
    }
    Ok((loopback(value)?, "desktop"))
}

#[cfg(test)]
pub(crate) fn redirect_target_for_tests(s: &AppState, value: &str) -> ApiResult<&'static str> {
    redirect_target(s, value).map(|(_, kind)| kind)
}

/// Where a request came from, for session lists and sign-in events.
/// The IP is never stored: only a keyed hash, enough to tell sessions apart.
pub(crate) struct ClientInfo {
    pub user_agent: String,
    pub ip_hash: String,
}
pub(crate) fn client_info(s: &AppState, headers: &HeaderMap) -> ClientInfo {
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    let ip = headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let ip_hash = if ip.is_empty() || ip.len() > 64 {
        String::new()
    } else {
        let salt = s
            .config
            .vps_auth
            .as_ref()
            .map(|a| hex::encode(&a.signing_key[..8]))
            .unwrap_or_default();
        hash(&format!("{salt}:{ip}"))[..16].to_owned()
    };
    ClientInfo { user_agent, ip_hash }
}

/// Append a sign-in event. Failures to record never block the sign-in itself.
pub(crate) async fn record_event(
    s: &AppState,
    user: Option<&str>,
    kind: &str,
    ok: bool,
    client_kind: &str,
    info: &ClientInfo,
    detail: &str,
) {
    // Unknown accounts are stored as '' (the Any driver cannot bind a NULL string).
    let result = sqlx::query("INSERT INTO auth_events(id,user_id,kind,ok,client_kind,ip_hash,user_agent,detail,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(user.unwrap_or_default().to_owned())
        .bind(kind)
        .bind(ok as i64)
        .bind(client_kind)
        .bind(&info.ip_hash)
        .bind(&info.user_agent)
        .bind(detail)
        .bind(crate::routes::now())
        .execute(&s.db)
        .await;
    if let Err(error) = result {
        tracing::warn!(%error, "auth event not recorded");
    }
}

#[derive(Deserialize)]
pub struct Start {
    redirect_uri: String,
    challenge: String,
}

pub async fn start(
    State(s): State<AppState>,
    Json(input): Json<Start>,
) -> ApiResult<(HeaderMap, Json<Value>)> {
    let settings = config(&s)?;
    let (redirect, client_kind) = redirect_target(&s, &input.redirect_uri)?;
    if input.challenge.len() != 43
        || !URL_SAFE_NO_PAD
            .decode(&input.challenge)
            .is_ok_and(|value| value.len() == 32)
    {
        return Err(ApiError::bad("Invalid sign-in challenge"));
    }
    sqlx::query("DELETE FROM login_flows WHERE expires_at < $1")
        .bind(now())
        .execute(&s.db)
        .await?;
    let active: i64 = sqlx::query_scalar("SELECT count(*) FROM login_flows")
        .fetch_one(&s.db)
        .await?;
    if active >= 512 {
        return Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "BUSY",
            "Sign-in is busy. Retry shortly.".into(),
        ));
    }
    let state = credential();
    let nonce = credential();
    let verifier = credential();
    sqlx::query("INSERT INTO login_flows (state_hash, redirect_uri, desktop_challenge, provider_verifier, nonce, expires_at, client_kind) VALUES ($1,$2,$3,$4,$5,$6,$7)")
        .bind(hash(&state)).bind(redirect.as_str()).bind(input.challenge).bind(&verifier)
        .bind(&nonce).bind(now() + 300).bind(client_kind).execute(&s.db).await?;
    let mut authorization = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    authorization
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &settings.client_id)
        .append_pair("redirect_uri", &callback_uri(&s))
        .append_pair("scope", "openid email")
        .append_pair("state", &state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge(&verifier))
        .append_pair("code_challenge_method", "S256")
        .append_pair("prompt", "select_account");
    Ok((
        private_headers(),
        Json(json!({"url":authorization.as_str()})),
    ))
}

pub(crate) fn uses_loopback_callback(s: &AppState) -> bool {
    s.config.owner_pilot
        && s.config
            .vps_auth
            .as_ref()
            .is_some_and(|settings| settings.loopback_callback)
}

fn callback_uri(s: &AppState) -> String {
    if uses_loopback_callback(s) {
        return "http://127.0.0.1:8787/v1/oauth/google/callback".into();
    }
    format!("{}/v1/auth/google/callback", s.config.public_api_url)
}

pub(crate) async fn is_login_flow(s: &AppState, state: &str) -> ApiResult<bool> {
    if !uses_loopback_callback(s) || !valid_credential(state) {
        return Ok(false);
    }
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM login_flows WHERE state_hash=$1 AND expires_at>=$2)",
    )
    .bind(hash(state))
    .bind(now())
    .fetch_one(&s.db)
    .await?)
}

pub(crate) async fn loopback_oauth(
    s: AppState,
    state: String,
    code: Option<String>,
) -> ApiResult<(HeaderMap, Redirect)> {
    callback(State(s), HeaderMap::new(), Query(Callback { state, code })).await
}

#[derive(Deserialize)]
pub struct Callback {
    state: String,
    code: Option<String>,
}

#[derive(Deserialize)]
struct Identity {
    sub: String,
    email: String,
    email_verified: bool,
    nonce: String,
    azp: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    picture: Option<String>,
}

/// A display name for the account menu: trimmed, single-line, length-bounded.
/// Returns None for anything empty or suspect, so the UI falls back to the email.
fn clean_name(name: Option<&str>) -> Option<String> {
    let name = name?.trim();
    (!name.is_empty() && name.len() <= 120 && !name.chars().any(char::is_control))
        .then(|| name.to_string())
}

/// A Google avatar URL to show in the app: https only, length-bounded, on a
/// Google user-content host so a tampered id_token cannot point it elsewhere.
fn clean_avatar(url: Option<&str>) -> Option<String> {
    let raw = url?.trim();
    if raw.is_empty() || raw.len() > 512 {
        return None;
    }
    let parsed = url::Url::parse(raw).ok()?;
    let host = parsed.host_str()?;
    (parsed.scheme() == "https"
        && (host == "lh3.googleusercontent.com" || host.ends_with(".googleusercontent.com")))
    .then(|| raw.to_string())
}

async fn identity(s: &AppState, code: &str, verifier: &str, nonce: &str) -> ApiResult<Identity> {
    let settings = config(s)?;
    let unavailable = || ApiError::config("Google sign-in");
    let response = s
        .http
        .post(GOOGLE_TOKEN_URL)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &settings.client_id),
            ("client_secret", &settings.client_secret),
            ("code", code),
            ("redirect_uri", &callback_uri(s)),
            ("code_verifier", verifier),
        ])
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !response.status().is_success() {
        return Err(ApiError::unauthenticated());
    }
    let data: Value = serde_json::from_slice(
        &crate::sampledrive::bounded_body(response, 64 * 1024)
            .await
            .map_err(|_| unavailable())?,
    )
    .map_err(|_| unavailable())?;
    let token = data["id_token"]
        .as_str()
        .filter(|token| token.len() <= 16384)
        .ok_or_else(ApiError::unauthenticated)?;
    let header = jsonwebtoken::decode_header(token).map_err(|_| ApiError::unauthenticated())?;
    let kid = header
        .kid
        .filter(|_| header.alg == Algorithm::RS256)
        .ok_or_else(ApiError::unauthenticated)?;
    let response = s
        .http
        .get("https://www.googleapis.com/oauth2/v3/certs")
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .map_err(|_| unavailable())?;
    let keys: JwkSet = serde_json::from_slice(
        &crate::sampledrive::bounded_body(response, 64 * 1024)
            .await
            .map_err(|_| unavailable())?,
    )
    .map_err(|_| unavailable())?;
    let key = keys
        .find(&kid)
        .and_then(|jwk| DecodingKey::from_jwk(jwk).ok())
        .ok_or_else(ApiError::unauthenticated)?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&["https://accounts.google.com", "accounts.google.com"]);
    validation.set_audience(&[&settings.client_id]);
    validation.set_required_spec_claims(&["iss", "aud", "exp", "sub"]);
    validation.leeway = 10;
    let identity = jsonwebtoken::decode::<Identity>(token, &key, &validation)
        .map_err(|_| ApiError::unauthenticated())?
        .claims;
    if identity.nonce != nonce
        || !identity.email_verified
        || identity
            .azp
            .as_ref()
            .is_some_and(|azp| azp != &settings.client_id)
        || identity.sub.is_empty()
        || identity.sub.len() > 255
        || !identity.sub.is_ascii()
        || identity.email.is_empty()
        || identity.email.len() > 320
        || identity.email.chars().any(char::is_control)
    {
        return Err(ApiError::unauthenticated());
    }
    Ok(identity)
}

async fn account(s: &AppState, identity: Identity) -> ApiResult<String> {
    let display_name = clean_name(identity.name.as_deref());
    let avatar_url = clean_avatar(identity.picture.as_deref());
    let mut tx = s.db.begin().await?;
    if let Some(id) =
        sqlx::query_scalar::<_, String>("SELECT user_id FROM google_identities WHERE google_sub=$1")
            .bind(&identity.sub)
            .fetch_optional(&mut *tx)
            .await?
    {
        if s.config.owner_only && id != s.config.owner_user_id {
            return Err(ApiError::forbidden());
        }
        // Refresh the profile each sign-in: the name or avatar may have changed.
        sqlx::query("UPDATE users SET email=$1, display_name=$2, avatar_url=$3 WHERE id=$4")
            .bind(identity.email)
            .bind(&display_name)
            .bind(&avatar_url)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        return Ok(id);
    }
    // The Owner's Gmail always links to the provisioned Owner UUID; with public
    // sign-in other identities fall through to ordinary pending sign-up below.
    if s.config.owner_pilot
        && (s.config.owner_only || identity.email.eq_ignore_ascii_case(&s.config.pilot_owner_email))
    {
        // The provisioned Gmail is verified by Google's signed ID token. Once
        // enrolled, only the stable Google subject can access this workspace.
        if !identity
            .email
            .eq_ignore_ascii_case(&s.config.pilot_owner_email)
        {
            return Err(ApiError::forbidden());
        }
        let id = &s.config.owner_user_id;
        let linked: i64 =
            sqlx::query_scalar("SELECT count(*) FROM google_identities WHERE user_id=$1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        if linked != 0 {
            return Err(ApiError::forbidden());
        }
        sqlx::query("INSERT INTO users(id,email,status,display_name,avatar_url,created_at) VALUES($1,$2,'active',$3,$4,$5) ON CONFLICT(id) DO NOTHING")
            .bind(id).bind(&identity.email).bind(&display_name).bind(&avatar_url).bind(crate::routes::now()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO google_identities(google_sub,user_id) VALUES($1,$2)")
            .bind(identity.sub)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO wallets(user_id,balance) VALUES($1,0) ON CONFLICT(user_id) DO NOTHING",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        return Ok(id.clone());
    }
    let exists: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE lower(email)=lower($1)")
        .bind(&identity.email)
        .fetch_one(&mut *tx)
        .await?;
    if exists != 0 {
        return Err(ApiError::conflict(
            "This account needs to be linked by the workspace Owner.",
        ));
    }
    let id = uuid::Uuid::new_v4().to_string();
    // New accounts can use the app at once; there is no approval step. An
    // admin can still suspend an account from the Admin's Users page.
    sqlx::query("INSERT INTO users(id,email,status,display_name,avatar_url,created_at) VALUES($1,$2,'active',$3,$4,$5)")
        .bind(&id)
        .bind(identity.email)
        .bind(&display_name)
        .bind(&avatar_url)
        .bind(crate::routes::now())
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO wallets(user_id,balance) VALUES($1,0)")
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO google_identities(google_sub,user_id) VALUES($1,$2)")
        .bind(identity.sub)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn callback(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<Callback>,
) -> ApiResult<(HeaderMap, Redirect)> {
    config(&s)?;
    if !valid_credential(&input.state) {
        return Err(ApiError::unauthenticated());
    }
    let flow = sqlx::query("DELETE FROM login_flows WHERE state_hash=$1 AND expires_at>=$2 RETURNING redirect_uri, desktop_challenge, provider_verifier, nonce, client_kind")
        .bind(hash(&input.state)).bind(now()).fetch_optional(&s.db).await?.ok_or_else(ApiError::unauthenticated)?;
    let (mut redirect, client_kind) = redirect_target(&s, &flow.try_get::<String, _>("redirect_uri")?)?;
    if flow.try_get::<String, _>("client_kind")? != client_kind {
        return Err(ApiError::unauthenticated());
    }
    let info = client_info(&s, &headers);
    let Some(code) = input
        .code
        .filter(|code| !code.is_empty() && code.len() <= 2048)
    else {
        redirect
            .query_pairs_mut()
            .append_pair("error", "access_denied");
        return Ok((private_headers(), Redirect::to(redirect.as_str())));
    };
    let identity = match identity(
        &s,
        &code,
        &flow.try_get::<String, _>("provider_verifier")?,
        &flow.try_get::<String, _>("nonce")?,
    )
    .await
    {
        Ok(identity) => identity,
        Err(_) => {
            record_event(&s, None, "login", false, client_kind, &info, "provider").await;
            redirect
                .query_pairs_mut()
                .append_pair("error", "provider_unavailable");
            return Ok((private_headers(), Redirect::to(redirect.as_str())));
        }
    };
    // Admin Web never creates accounts: only an existing, linked staff member continues.
    let user = if client_kind == ADMIN_CLIENT {
        let linked = sqlx::query_scalar::<_, String>("SELECT user_id FROM google_identities WHERE google_sub=$1")
            .bind(&identity.sub)
            .fetch_optional(&s.db)
            .await?;
        match linked {
            Some(id) if crate::rbac::role_of(&s, &id).await?.is_some() => Ok(id),
            other => {
                record_event(&s, other.as_deref(), "login", false, client_kind, &info, "not_staff").await;
                redirect.query_pairs_mut().append_pair("error", "not_staff");
                return Ok((private_headers(), Redirect::to(redirect.as_str())));
            }
        }
    } else {
        account(&s, identity).await
    };
    let user = match user {
        Ok(user) => user,
        Err(error) if s.config.owner_only && error.0 == StatusCode::FORBIDDEN => {
            redirect
                .query_pairs_mut()
                .append_pair("error", "owner_only");
            return Ok((private_headers(), Redirect::to(redirect.as_str())));
        }
        Err(error) if error.0 == StatusCode::CONFLICT => {
            redirect
                .query_pairs_mut()
                .append_pair("error", "link_required");
            return Ok((private_headers(), Redirect::to(redirect.as_str())));
        }
        Err(error) => return Err(error),
    };
    let ticket = credential();
    sqlx::query("DELETE FROM login_tickets WHERE expires_at < $1")
        .bind(now())
        .execute(&s.db)
        .await?;
    sqlx::query("INSERT INTO login_tickets(ticket_hash,desktop_challenge,user_id,expires_at,client_kind) VALUES($1,$2,$3,$4,$5)")
        .bind(hash(&ticket)).bind(flow.try_get::<String,_>("desktop_challenge")?).bind(user).bind(now()+60).bind(client_kind).execute(&s.db).await?;
    redirect.query_pairs_mut().append_pair("code", &ticket);
    Ok((private_headers(), Redirect::to(redirect.as_str())))
}

/// What a refresh session remembers about where it came from.
pub(crate) struct SessionMeta {
    pub client_kind: String,
    pub user_agent: String,
    pub ip_hash: String,
    pub created_at: i64,
    pub mfa_at: Option<i64>,
}

pub(crate) async fn issue(
    s: &AppState,
    tx: &mut Transaction<'_, Any>,
    user: &str,
    expiry: i64,
    meta: &SessionMeta,
) -> ApiResult<Value> {
    if s.config.owner_only && user != s.config.owner_user_id {
        return Err(ApiError::forbidden());
    }
    let email = sqlx::query_scalar::<_, String>(
        "SELECT email FROM users WHERE id=$1 AND status IN ('active','pending')",
    )
    .bind(user)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(ApiError::forbidden)?;
    let access = jsonwebtoken::encode(
        &Header::new(Algorithm::HS256),
        &json!({"sub":user,"iss":s.config.public_api_url,"aud":"r9-cloud","exp":now()+ACCESS_TTL,"email":email,"role":"authenticated",
            "amr":if meta.mfa_at.is_some() && meta.client_kind==ADMIN_CLIENT {"mfa"} else {"pwd"}}),
        &EncodingKey::from_secret(&config(s)?.signing_key),
    ).map_err(|_| ApiError::config("Session signing"))?;
    let refresh = credential();
    // SQL NULL literal: the sqlx Any driver cannot bind a NULL integer for PostgreSQL.
    let mfa_sql = match meta.mfa_at {
        Some(at) => at.to_string(),
        None => "NULL".into(),
    };
    sqlx::query(&format!("INSERT INTO login_sessions(token_hash,user_id,expires_at,client_kind,user_agent,ip_hash,created_at,last_seen_at,mfa_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,{mfa_sql})"))
        .bind(hash(&refresh))
        .bind(user)
        .bind(expiry)
        .bind(&meta.client_kind)
        .bind(&meta.user_agent)
        .bind(&meta.ip_hash)
        .bind(meta.created_at)
        .bind(now())
        .execute(&mut **tx)
        .await?;
    Ok(json!({"access_token":access,"refresh_token":refresh,"expires_in":ACCESS_TTL}))
}

#[derive(Deserialize)]
pub struct Exchange {
    code: String,
    verifier: String,
}

pub async fn exchange(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Exchange>,
) -> ApiResult<(HeaderMap, Json<Value>)> {
    config(&s)?;
    if !valid_credential(&input.code) || !valid_credential(&input.verifier) {
        return Err(ApiError::unauthenticated());
    }
    let info = client_info(&s, &headers);
    let mut tx = s.db.begin().await?;
    let ticket = sqlx::query("DELETE FROM login_tickets WHERE ticket_hash=$1 AND desktop_challenge=$2 AND expires_at>=$3 RETURNING user_id, client_kind")
        .bind(hash(&input.code)).bind(challenge(&input.verifier)).bind(now())
        .fetch_optional(&mut *tx).await?.ok_or_else(ApiError::unauthenticated)?;
    let user: String = ticket.try_get("user_id")?;
    let client_kind: String = ticket.try_get("client_kind")?;
    if client_kind == ADMIN_CLIENT && crate::rbac::role_of(&s, &user).await?.is_none() {
        return Err(ApiError::forbidden());
    }
    sqlx::query("DELETE FROM login_sessions WHERE expires_at < $1")
        .bind(now())
        .execute(&mut *tx)
        .await?;
    let ttl = if client_kind == ADMIN_CLIENT { ADMIN_SESSION_TTL } else { SESSION_TTL };
    let meta = SessionMeta {
        client_kind: client_kind.clone(),
        user_agent: info.user_agent.clone(),
        ip_hash: info.ip_hash.clone(),
        created_at: now(),
        mfa_at: None,
    };
    let tokens = issue(&s, &mut tx, &user, now() + ttl, &meta).await?;
    tx.commit().await?;
    record_event(&s, Some(&user), "login", true, &client_kind, &info, "").await;
    if client_kind == "desktop" {
        crate::admin_modules::record_usage(&s, &user, "login", "", &headers);
    }
    Ok((private_headers(), Json(tokens)))
}

#[derive(Deserialize)]
pub struct Refresh {
    refresh_token: String,
}

pub async fn refresh(
    State(s): State<AppState>,
    Json(input): Json<Refresh>,
) -> ApiResult<(HeaderMap, Json<Value>)> {
    config(&s)?;
    if !valid_credential(&input.refresh_token) {
        return Err(ApiError::unauthenticated());
    }
    let mut tx = s.db.begin().await?;
    let session = sqlx::query("DELETE FROM login_sessions WHERE token_hash=$1 AND expires_at>=$2 RETURNING user_id,expires_at,client_kind,user_agent,ip_hash,created_at,mfa_at")
        .bind(hash(&input.refresh_token)).bind(now()).fetch_optional(&mut *tx).await?.ok_or_else(ApiError::unauthenticated)?;
    let user: String = session.try_get("user_id")?;
    let meta = session_meta(&session)?;
    // A removed staff role ends Admin Web sessions at the next refresh.
    if meta.client_kind == ADMIN_CLIENT && crate::rbac::role_of(&s, &user).await?.is_none() {
        tx.commit().await?;
        return Err(ApiError::unauthenticated());
    }
    let tokens = issue(&s, &mut tx, &user, session.try_get("expires_at")?, &meta).await?;
    tx.commit().await?;
    Ok((private_headers(), Json(tokens)))
}

pub(crate) fn session_meta(row: &sqlx::any::AnyRow) -> ApiResult<SessionMeta> {
    Ok(SessionMeta {
        client_kind: row.try_get::<Option<String>, _>("client_kind")?.unwrap_or_else(|| "desktop".into()),
        user_agent: row.try_get::<Option<String>, _>("user_agent")?.unwrap_or_default(),
        ip_hash: row.try_get::<Option<String>, _>("ip_hash")?.unwrap_or_default(),
        created_at: row.try_get::<Option<i64>, _>("created_at")?.unwrap_or_else(now),
        mfa_at: row.try_get::<Option<i64>, _>("mfa_at")?,
    })
}

pub async fn revoke(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Refresh>,
) -> ApiResult<StatusCode> {
    config(&s)?;
    if valid_credential(&input.refresh_token) {
        let row = sqlx::query("DELETE FROM login_sessions WHERE token_hash=$1 RETURNING user_id, client_kind")
            .bind(hash(&input.refresh_token))
            .fetch_optional(&s.db)
            .await?;
        if let Some(row) = row {
            let kind = row
                .try_get::<Option<String>, _>("client_kind")?
                .unwrap_or_else(|| "desktop".into());
            let user: String = row.try_get("user_id")?;
            record_event(&s, Some(&user), "logout", true, &kind, &client_info(&s, &headers), "").await;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod pilot_tests {
    use super::*;

    #[tokio::test]
    async fn pilot_links_the_configured_gmail_once_and_preserves_owner_uuid() {
        let (_directory, mut s) = crate::security_tests::setup().await;
        let config = std::sync::Arc::make_mut(&mut s.config);
        config.owner_pilot = true;
        config.owner_only = true;
        config.pilot_owner_email = "pilot-owner@gmail.com".into();
        let original_id = config.owner_user_id.clone();
        let identity = |sub: &str, email: &str| Identity {
            sub: sub.into(),
            email: email.into(),
            email_verified: true,
            nonce: String::new(),
            azp: None,
            name: None,
            picture: None,
        };
        assert_eq!(
            account(&s, identity("other-google", "other@gmail.com"))
                .await
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            account(&s, identity("provisioned-google", "pilot-owner@gmail.com"))
                .await
                .unwrap(),
            original_id
        );
        assert_eq!(
            account(&s, identity("different-google", "pilot-owner@gmail.com"))
                .await
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        let balance: i64 = sqlx::query_scalar("SELECT balance FROM wallets WHERE user_id=$1")
            .bind(&original_id)
            .fetch_one(&s.db)
            .await
            .unwrap();
        assert_eq!(balance, 5);
    }

    #[tokio::test]
    async fn public_signin_keeps_owner_link_and_admits_others_at_once() {
        let (_directory, mut s) = crate::security_tests::setup().await;
        let config = std::sync::Arc::make_mut(&mut s.config);
        config.owner_pilot = true;
        config.owner_only = false;
        config.pilot_owner_email = "pilot-owner@gmail.com".into();
        let owner_id = config.owner_user_id.clone();
        let identity = |sub: &str, email: &str| Identity {
            sub: sub.into(),
            email: email.into(),
            email_verified: true,
            nonce: String::new(),
            azp: None,
            name: None,
            picture: None,
        };
        assert_eq!(
            account(&s, identity("owner-google", "pilot-owner@gmail.com")).await.unwrap(),
            owner_id
        );
        let customer = account(&s, identity("customer-google", "customer@gmail.com")).await.unwrap();
        assert_ne!(customer, owner_id);
        let status: String = sqlx::query_scalar("SELECT status FROM users WHERE id=$1")
            .bind(&customer)
            .fetch_one(&s.db)
            .await
            .unwrap();
        assert_eq!(status, "active");
        // A second Google subject can still never take over the Owner's Gmail.
        assert_eq!(
            account(&s, identity("attacker-google", "pilot-owner@gmail.com")).await.unwrap_err().0,
            StatusCode::FORBIDDEN
        );
    }
}
