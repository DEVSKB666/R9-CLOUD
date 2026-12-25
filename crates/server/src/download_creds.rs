use crate::connections::{seal, unseal};
use crate::error::{ApiError, ApiResult};
use crate::rbac::{perm, Staff};
use crate::AppState;
use axum::extract::State;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;

fn creds_dir(s: &AppState) -> PathBuf {
    s.config.cloud_data_dir.join("download-creds")
}

const KEYS: &[&str] = &[
    "deezer_arl",
    "tidal_access_token",
    "tidal_refresh_token",
    "tidal_user_id",
    "tidal_country_code",
    "tidal_token_expiry",
    "qobuz_token",
    "qobuz_app_id",
    "qobuz_app_secret",
];

async fn read_cred(s: &AppState, key: &str) -> String {
    let path = creds_dir(s).join(format!("{key}.sealed"));
    match tokio::fs::read_to_string(&path).await {
        Ok(sealed) => unseal(&s.config, &sealed).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

async fn write_cred(s: &AppState, key: &str, value: &str) -> anyhow::Result<()> {
    let dir = creds_dir(s);
    tokio::fs::create_dir_all(&dir).await?;
    if value.is_empty() {
        tokio::fs::remove_file(dir.join(format!("{key}.sealed")))
            .await
            .ok();
        return Ok(());
    }
    let sealed = seal(&s.config, value)?;
    tokio::fs::write(dir.join(format!("{key}.sealed")), sealed).await?;
    Ok(())
}

/// `GET /v1/dl/creds` — desktop app fetches shared credentials (no auth required).
pub async fn get_creds(State(s): State<AppState>) -> Json<Value> {
    let mut out = serde_json::Map::new();
    for &key in KEYS {
        let val = read_cred(&s, key).await;
        if key == "tidal_token_expiry" {
            out.insert(key.into(), json!(val.parse::<i64>().unwrap_or(0)));
        } else {
            out.insert(key.into(), json!(val));
        }
    }
    Json(Value::Object(out))
}

/// `GET /v1/admin/download-creds` — admin reads which credentials are configured (masked).
pub async fn admin_get(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
) -> ApiResult<Json<Value>> {
    let mut items = Vec::new();
    for &key in KEYS {
        let val = read_cred(&s, key).await;
        items.push(json!({
            "key": key,
            "configured": !val.is_empty(),
            "preview": if val.is_empty() { String::new() } else { mask(&val) },
        }));
    }
    Ok(Json(json!({ "credentials": items })))
}

fn mask(s: &str) -> String {
    if s.len() <= 6 {
        "*".repeat(s.len())
    } else {
        format!("{}…{}", &s[..3], &s[s.len() - 3..])
    }
}

#[derive(Deserialize)]
pub struct SetCredsInput {
    credentials: Vec<CredEntry>,
}

#[derive(Deserialize)]
pub struct CredEntry {
    key: String,
    value: String,
}

/// `PUT /v1/admin/download-creds` — admin sets credentials (sealed on disk).
pub async fn admin_set(
    State(s): State<AppState>,
    _: Staff<perm::SettingsWrite>,
    Json(input): Json<SetCredsInput>,
) -> ApiResult<Json<Value>> {
    let mut saved = Vec::new();
    for entry in &input.credentials {
        if !KEYS.contains(&entry.key.as_str()) {
            return Err(ApiError::bad(format!("Unknown credential key: {}", entry.key)));
        }
        write_cred(&s, &entry.key, &entry.value).await?;
        saved.push(&entry.key);
    }
    Ok(Json(json!({ "saved": saved })))
}
