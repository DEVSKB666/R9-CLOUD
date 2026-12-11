//! Owner-only Google authorization. Refresh tokens and upload sessions are sealed at rest.
use crate::{
    config::Config,
    error::{ApiError, ApiResult},
    AppState,
};
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use anyhow::{ensure, Context, Result};
use axum::{
    extract::{Query, State},
    response::{Html, IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{fs, path::PathBuf};
const SCOPES: &str =
    "https://www.googleapis.com/auth/drive.readonly https://www.googleapis.com/auth/drive.file";
fn secret_dir(c: &Config) -> Result<PathBuf> {
    let dir = c.cloud_data_dir.join("secrets");
    ensure!(
        !c.cloud_data_dir.is_symlink() && !dir.is_symlink(),
        "Unsafe backend secrets location"
    );
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}
fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    ensure!(!path.is_symlink(), "Unsafe secrets file");
    let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&tmp, path)?;
    Ok(())
}
fn key(c: &Config) -> Result<Vec<u8>> {
    let path = secret_dir(c)?.join("drive.key");
    ensure!(!path.is_symlink(), "Unsafe secrets key");
    if !path.exists() {
        let mut bytes = Vec::from(*uuid::Uuid::new_v4().as_bytes());
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
        // create_new ensures concurrent initialization cannot replace a live encryption key.
        use std::io::Write;
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                file.write_all(&bytes)?;
                file.sync_all()?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    let bytes = fs::read(path)?;
    ensure!(bytes.len() == 32, "Invalid backend encryption key");
    Ok(bytes)
}
pub(crate) fn seal(c: &Config, plain: &str) -> Result<String> {
    let cipher = Aes256Gcm::new_from_slice(&key(c)?)
        .map_err(|_| anyhow::anyhow!("Invalid encryption key"))?;
    let random = uuid::Uuid::new_v4();
    let nonce = &random.as_bytes()[..12];
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(nonce), plain.as_bytes())
        .map_err(|_| anyhow::anyhow!("Secret encryption failed"))?;
    let mut data = nonce.to_vec();
    data.extend(ciphertext);
    Ok(URL_SAFE_NO_PAD.encode(data))
}
pub(crate) fn unseal(c: &Config, sealed: &str) -> Result<String> {
    let data = URL_SAFE_NO_PAD.decode(sealed)?;
    ensure!(data.len() >= 28, "Invalid encrypted secret");
    let cipher = Aes256Gcm::new_from_slice(&key(c)?)
        .map_err(|_| anyhow::anyhow!("Invalid encryption key"))?;
    let bytes = cipher
        .decrypt(Nonce::from_slice(&data[..12]), &data[12..])
        .map_err(|_| anyhow::anyhow!("Secret authentication failed"))?;
    Ok(String::from_utf8(bytes)?)
}
fn client_path(c: &Config) -> PathBuf {
    c.cloud_data_dir.join("secrets/drive.client")
}
/// The Google OAuth client for Drive: the one the owner set in the app
/// (kept sealed with the Drive key), else the one from the environment.
pub(crate) fn client(c: &Config) -> Result<(String, String)> {
    let path = client_path(c);
    ensure!(!path.is_symlink(), "Unsafe Drive client file");
    if path.is_file() {
        let value: Value = serde_json::from_str(&unseal(c, &fs::read_to_string(path)?)?)?;
        let id = value["clientId"].as_str().unwrap_or_default().to_owned();
        let secret = value["clientSecret"].as_str().unwrap_or_default().to_owned();
        if !id.is_empty() && !secret.is_empty() {
            return Ok((id, secret));
        }
    }
    Ok((c.google_client_id.clone(), c.google_client_secret.clone()))
}
fn client_source(c: &Config) -> &'static str {
    if client_path(c).is_file() {
        "app"
    } else if !c.google_client_id.is_empty() {
        "environment"
    } else {
        "none"
    }
}
pub(crate) fn valid_client(id: &str, secret: &str) -> bool {
    let id_ok = id.len() <= 200
        && id.ends_with(".apps.googleusercontent.com")
        && id.len() > ".apps.googleusercontent.com".len()
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_');
    let secret_ok = (10..=200).contains(&secret.len())
        && secret.bytes().all(|b| b.is_ascii_graphic());
    id_ok && secret_ok
}
fn token_path(c: &Config) -> PathBuf {
    c.cloud_data_dir.join("secrets/drive.token")
}
pub(crate) fn credential_revision(c: &Config) -> Result<String> {
    let path = token_path(c);
    ensure!(!path.is_symlink(), "Unsafe Drive token file");
    let mut hash = Sha256::new();
    hash.update(client(c)?.0.as_bytes());
    if path.is_file() {
        hash.update(fs::read(path)?);
    } else {
        hash.update(c.google_refresh_token.as_bytes());
    }
    Ok(hex::encode(hash.finalize()))
}
pub(crate) fn rejected(c: &Config) -> Result<bool> {
    let path = token_path(c).with_extension("rejected");
    ensure!(!path.is_symlink(), "Unsafe Drive rejection marker");
    match fs::read_to_string(path) {
        Ok(revision) => Ok(revision == credential_revision(c)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}
pub(crate) fn reject(c: &Config, revision: &str) -> Result<()> {
    secret_dir(c)?;
    write_private(&token_path(c).with_extension("rejected"), revision.as_bytes())
}
pub(crate) fn connected(c: &Config) -> bool {
    !token_path(c).with_extension("disabled").exists()
        && client(c).is_ok_and(|(id, _)| !id.is_empty())
        && (token_path(c).is_file() || !c.google_refresh_token.is_empty())
}
pub(crate) fn saved(c: &Config) -> Result<Option<Value>> {
    let path = token_path(c);
    ensure!(!path.is_symlink(), "Unsafe Drive token file");
    if !path.exists() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&unseal(
        c,
        &fs::read_to_string(path)?,
    )?)?))
}
fn save(c: &Config, value: &Value) -> Result<()> {
    secret_dir(c)?;
    write_private(&token_path(c), seal(c, &value.to_string())?.as_bytes())?;
    let disabled = token_path(c).with_extension("disabled");
    if disabled.is_file() {
        fs::remove_file(disabled)?;
    }
    Ok(())
}
pub(crate) fn refresh_token(c: &Config) -> Result<String> {
    ensure!(
        !token_path(c).with_extension("disabled").exists(),
        "Reconnect Google Drive"
    );
    if let Some(value) = saved(c)? {
        ensure!(
            value["ownerId"].as_str() == Some(c.owner_user_id.as_str()),
            "Drive connection belongs to a different configured owner"
        );
        return Ok(value["refreshToken"]
            .as_str()
            .context("Reconnect Google Drive")?
            .into());
    }
    ensure!(
        !c.google_refresh_token.is_empty(),
        "Connect Google Drive first"
    );
    Ok(c.google_refresh_token.clone())
}
pub(crate) fn rotated(c: &Config, new_token: Option<&str>) -> Result<()> {
    if let Some(new) = new_token {
        if let Some(mut value) = saved(c)? {
            value["refreshToken"] = json!(new);
            save(c, &value)?;
        }
    }
    Ok(())
}
pub async fn migrate(s: &AppState) -> Result<()> {
    crate::drive_extract::migrate(s).await
}
pub async fn start(State(s): State<AppState>, crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SettingsWrite>) -> ApiResult<Json<Value>> {
    let (client_id, client_secret) = client(&s.config)?;
    if client_id.is_empty() || client_secret.is_empty() {
        return Err(ApiError::config("Google OAuth client"));
    }
    let redirect = url::Url::parse(&s.config.google_redirect_uri)
        .map_err(|_| ApiError::bad("Invalid OAuth redirect URI"))?;
    if redirect.scheme() != "https"
        && !(redirect.scheme() == "http"
            && matches!(
                redirect.host_str(),
                Some("127.0.0.1" | "localhost" | "[::1]")
            ))
    {
        return Err(ApiError::bad(
            "OAuth redirect must use HTTPS outside loopback",
        ));
    }
    let state = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let hash = hex::encode(Sha256::digest(state.as_bytes()));
    sqlx::query("DELETE FROM drive_oauth_flows WHERE expires_at<$1 OR used=1")
        .bind(chrono::Utc::now().timestamp())
        .execute(&s.db)
        .await?;
    sqlx::query("INSERT INTO drive_oauth_flows(state_hash,owner_id,verifier,expires_at) VALUES($1,$2,$3,$4)").bind(&hash).bind(&owner.sub).bind(seal(&s.config,&verifier)?).bind(chrono::Utc::now().timestamp()+600).execute(&s.db).await?;
    let mut url = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_id", client_id.as_str()),
        ("redirect_uri", s.config.google_redirect_uri.as_str()),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("access_type", "offline"),
        ("prompt", "consent"),
        ("state", &state),
        (
            "code_challenge",
            &URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        ),
        ("code_challenge_method", "S256"),
    ]);
    Ok(Json(json!({"url":url.to_string(),"flowId":hash})))
}
#[derive(Deserialize)]
pub struct Callback {
    #[serde(default)]
    state: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    error: String,
}
pub async fn callback(
    State(s): State<AppState>,
    Query(q): Query<Callback>,
) -> ApiResult<Response> {
    if crate::vps_auth::is_login_flow(&s, &q.state).await? {
        let code = q.error.is_empty().then_some(q.code).filter(|code| !code.is_empty());
        let response = crate::vps_auth::loopback_oauth(s, q.state, code).await?;
        return Ok(response.into_response());
    }
    if q.state.len() != 64 || q.code.len() > 4096 {
        return Err(ApiError::bad("Invalid Google authorization response"));
    }
    let hash = hex::encode(Sha256::digest(q.state.as_bytes()));
    // Claiming the flow atomically before the exchange makes callback replay impossible.
    let row=sqlx::query("UPDATE drive_oauth_flows SET used=1 WHERE state_hash=$1 AND used=0 AND expires_at>$2 AND owner_id=$3 RETURNING verifier").bind(hash).bind(chrono::Utc::now().timestamp()).bind(&s.config.owner_user_id).fetch_optional(&s.db).await?.ok_or_else(||ApiError::bad("Authorization expired or was already used; start again"))?;
    if !q.error.is_empty() || q.code.is_empty() {
        return Err(ApiError::bad(
            "Google authorization was declined; start again when ready",
        ));
    }
    let verifier = unseal(&s.config, &row.try_get::<String, _>("verifier")?)?;
    let (client_id, client_secret) = client(&s.config)?;
    let response = s
        .http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("redirect_uri", s.config.google_redirect_uri.as_str()),
            ("code", q.code.as_str()),
            ("code_verifier", verifier.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .map_err(|_| ApiError::bad("Google token exchange could not be reached"))?;
    if !response.status().is_success() {
        return Err(ApiError::bad(
            "Google token exchange was rejected; restart authorization",
        ));
    }
    let data: Value = response
        .json()
        .await
        .map_err(|_| ApiError::bad("Invalid Google token response"))?;
    let refresh = data["refresh_token"].as_str().ok_or_else(|| {
        ApiError::bad("Google did not grant offline access; reconnect with consent")
    })?;
    let scopes = data["scope"].as_str().unwrap_or("");
    if !SCOPES
        .split_whitespace()
        .all(|scope| scopes.split_whitespace().any(|v| v == scope))
    {
        return Err(ApiError::bad(
            "Both Drive read and app-file access are required",
        ));
    }
    save(
        &s.config,
        &json!({"ownerId":s.config.owner_user_id,"refreshToken":refresh,"scopes":scopes}),
    )?;
    s.sources.invalidate_token().await;
    let mut tx = s.db.begin().await?;
    crate::metadata::audit_tx(
        &mut tx,
        &s.config.owner_user_id,
        "drive.connected",
        "google-drive",
        json!({}),
        json!({"scopes":scopes}),
        "Owner completed Google authorization",
    )
    .await?;
    tx.commit().await?;
    s.sources.wake.notify_one();
    Ok(Html("<!doctype html><meta charset='utf-8'><title>R9 CLOUD</title><body style='font:18px system-ui;padding:48px'>Google Drive connected. You can close this tab and return to R9 CLOUD.</body>").into_response())
}
pub async fn status(State(s): State<AppState>, _owner: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let stored = saved(&s.config)?;
    let reauthorization_required = connected(&s.config) && rejected(&s.config)?;
    let is_owner = stored
        .as_ref()
        .is_some_and(|v| v["ownerId"].as_str() == Some(s.config.owner_user_id.as_str()));
    Ok(Json(
        json!({"configured":client(&s.config).is_ok_and(|(i,k)|!i.is_empty()&&!k.is_empty()),"clientId":client(&s.config).map(|c|c.0).unwrap_or_default(),"clientSource":client_source(&s.config),"redirectUri":s.config.google_redirect_uri,"connected":!reauthorization_required&&connected(&s.config)&&(is_owner||!s.config.google_refresh_token.is_empty()),"reauthorizationRequired":reauthorization_required,"source":if is_owner{"oauth"}else if !s.config.google_refresh_token.is_empty(){"environment"}else{"none"},"scopes":stored.as_ref().and_then(|v|v["scopes"].as_str()).unwrap_or(SCOPES).split_whitespace().collect::<Vec<_>>(),"extractRootId":s.sources.catalog.library.get_value("drive_extract_root")?}),
    ))
}
pub async fn disconnect(State(s): State<AppState>, crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SettingsWrite>) -> ApiResult<Json<Value>> {
    let refresh = refresh_token(&s.config).ok();
    let path = token_path(&s.config);
    if path.exists() {
        if path.is_symlink() {
            return Err(ApiError::bad("Unsafe Drive token file"));
        }
        fs::remove_file(path).map_err(anyhow::Error::from)?;
    }
    secret_dir(&s.config)?;
    write_private(
        &token_path(&s.config).with_extension("disabled"),
        b"disconnected",
    )?;
    s.sources.invalidate_token().await;
    let mut tx = s.db.begin().await?;
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "drive.disconnected",
        "google-drive",
        json!({}),
        json!({"connected":false}),
        "Owner disconnected Google Drive",
    )
    .await?;
    tx.commit().await?;
    sqlx::query("UPDATE drive_archive_jobs SET state='paused',updated_at=$1 WHERE state IN ('queued','running','retry')").bind(chrono::Utc::now().timestamp_millis()).execute(&s.db).await?;
    sqlx::query("DELETE FROM drive_oauth_flows WHERE owner_id=$1")
        .bind(owner.sub)
        .execute(&s.db)
        .await?;
    if let Some(token) = refresh {
        let _ = s
            .http
            .post("https://oauth2.googleapis.com/revoke")
            .form(&[("token", token)])
            .send()
            .await;
    }
    Ok(Json(
        json!({"ok":true,"environmentFallback":!s.config.google_refresh_token.is_empty()}),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInput {
    client_id: String,
    client_secret: String,
}
/// The owner sets the Google OAuth client for Drive from the app, so a new
/// client needs no change to the server's environment. The secret is kept
/// sealed and is never sent back. The old Drive sign-in is dropped: it
/// belongs to the old client, so the owner connects again.
pub async fn set_client(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SettingsWrite>,
    Json(input): Json<ClientInput>,
) -> ApiResult<Json<Value>> {
    let id = input.client_id.trim();
    let secret = input.client_secret.trim();
    if !valid_client(id, secret) {
        return Err(ApiError::bad(
            "Paste the Client ID (ends with .apps.googleusercontent.com) and its Client secret",
        ));
    }
    let before = client(&s.config)?.0;
    secret_dir(&s.config)?;
    write_private(
        &client_path(&s.config),
        seal(&s.config, &json!({"clientId":id,"clientSecret":secret}).to_string())?.as_bytes(),
    )?;
    if before != id {
        write_private(&token_path(&s.config).with_extension("disabled"), b"new client")?;
    }
    s.sources.invalidate_token().await;
    let mut tx = s.db.begin().await?;
    crate::metadata::audit_tx(
        &mut tx,
        &owner.sub,
        "drive.client",
        "google-drive",
        json!({"clientId":before}),
        json!({"clientId":id}),
        "Owner set the Google OAuth client for Drive",
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true,"clientId":id,"redirectUri":s.config.google_redirect_uri})))
}

// ---- Project Library storage folder ---------------------------------------
// Staff pick the Google Drive folder that uploaded project ZIPs land in. The id
// is kept in app_settings['project_drive_folder'] and read by projects.rs.

fn folder_id_ok(id: &str) -> ApiResult<()> {
    if !id.is_empty() && id.len() <= 256 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
        Ok(())
    } else {
        Err(ApiError::bad("Invalid Drive folder id"))
    }
}

#[derive(Deserialize)]
pub struct FolderQuery {
    #[serde(default)]
    pub parent: String,
}

/// List Drive folders (id + name), optionally only the children of `parent`.
pub async fn project_folders(
    State(s): State<AppState>,
    _: crate::rbac::Staff<crate::rbac::perm::SettingsWrite>,
    Query(q): Query<FolderQuery>,
) -> ApiResult<Json<Value>> {
    let parent = (!q.parent.is_empty()).then_some(q.parent.as_str());
    if let Some(parent) = parent {
        folder_id_ok(parent)?;
    }
    let folders = crate::drive_storage::list_folders(&s, parent)
        .await
        .map_err(|e| ApiError::bad(format!("ดึงรายชื่อโฟลเดอร์จาก Google Drive ไม่สำเร็จ: {e}")))?;
    Ok(Json(json!({ "folders": folders })))
}

/// The currently chosen destination folder id (empty if unset).
pub async fn get_project_folder(
    State(s): State<AppState>,
    _: crate::rbac::Staff<crate::rbac::perm::Read>,
) -> ApiResult<Json<Value>> {
    let id: Option<String> = sqlx::query_scalar("SELECT value FROM app_settings WHERE key=$1")
        .bind("project_drive_folder")
        .fetch_optional(&s.db)
        .await?;
    Ok(Json(json!({ "folderId": id.unwrap_or_default() })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetFolder {
    pub folder_id: String,
    #[serde(default)]
    pub folder_name: String,
}

/// Choose the destination folder for project uploads.
pub async fn set_project_folder(
    State(s): State<AppState>,
    crate::rbac::Staff(owner, ..): crate::rbac::Staff<crate::rbac::perm::SettingsWrite>,
    Json(b): Json<SetFolder>,
) -> ApiResult<Json<Value>> {
    folder_id_ok(&b.folder_id)?;
    sqlx::query(
        "INSERT INTO app_settings(key,value,updated_by,updated_at) VALUES($1,$2,$3,$4) \
         ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at",
    )
    .bind("project_drive_folder")
    .bind(&b.folder_id)
    .bind(&owner.sub)
    .bind(chrono::Utc::now().timestamp())
    .execute(&s.db)
    .await?;
    crate::admin::audit_now(&s, &owner.sub, "settings.project_folder", "project-drive-folder", json!({"folderId": b.folder_id, "folderName": b.folder_name}), "Set project Drive folder").await?;
    Ok(Json(json!({ "ok": true, "folderId": b.folder_id })))
}
