use crate::auth::User;
use crate::connections::{seal, unseal};
use crate::error::{ApiError, ApiResult};
use crate::rbac::{perm, Staff};
use crate::AppState;
use axum::extract::{Query, State};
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

/// `GET /v1/dl/creds` — signed-in user fetches shared credentials.
pub async fn get_creds(State(s): State<AppState>, user: User) -> ApiResult<Json<Value>> {
    let _ = &user; // auth verified by extractor
    let mut out = serde_json::Map::new();
    for &key in KEYS {
        let val = read_cred(&s, key).await;
        if key == "tidal_token_expiry" {
            out.insert(key.into(), json!(val.parse::<i64>().unwrap_or(0)));
        } else {
            out.insert(key.into(), json!(val));
        }
    }
    Ok(Json(Value::Object(out)))
}

// ── Download Logging ─────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct LogDownloadInput {
    pub track_title: Option<String>,
    pub artist: Option<String>,
    pub service: Option<String>,
    pub quality: Option<String>,
    pub source_url: Option<String>,
}

/// `POST /v1/dl/log` — app reports a download start.
pub async fn log_download(
    State(s): State<AppState>,
    user: User,
    Json(input): Json<LogDownloadInput>,
) -> ApiResult<Json<Value>> {
    let now = chrono::Utc::now().timestamp_millis();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO download_logs(user_id, user_email, track_title, artist, service, quality, source_url, status, created_at) \
         VALUES($1,$2,$3,$4,$5,$6,$7,'started',$8) RETURNING id",
    )
    .bind(&user.0.sub)
    .bind(&user.0.email)
    .bind(input.track_title.as_deref().unwrap_or(""))
    .bind(input.artist.as_deref().unwrap_or(""))
    .bind(input.service.as_deref().unwrap_or(""))
    .bind(input.quality.as_deref().unwrap_or(""))
    .bind(input.source_url.as_deref().unwrap_or(""))
    .bind(now)
    .fetch_one(&s.db)
    .await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct UpdateLogInput {
    pub id: i64,
    pub status: String,
    pub error_message: Option<String>,
    pub file_format: Option<String>,
    pub file_size_bytes: Option<i64>,
    pub duration_ms: Option<i64>,
}

/// `PUT /v1/dl/log` — app updates download status (completed/failed).
pub async fn update_download_log(
    State(s): State<AppState>,
    user: User,
    Json(input): Json<UpdateLogInput>,
) -> ApiResult<Json<Value>> {
    let now = chrono::Utc::now().timestamp_millis();
    sqlx::query(
        "UPDATE download_logs SET status=$1, error_message=$2, file_format=$3, \
         file_size_bytes=$4, duration_ms=$5, completed_at=$6 \
         WHERE id=$7 AND user_id=$8",
    )
    .bind(&input.status)
    .bind(input.error_message.as_deref().unwrap_or(""))
    .bind(input.file_format.as_deref().unwrap_or(""))
    .bind(input.file_size_bytes.unwrap_or(0))
    .bind(input.duration_ms.unwrap_or(0))
    .bind(now)
    .bind(input.id)
    .bind(&user.0.sub)
    .execute(&s.db)
    .await?;
    Ok(Json(json!({ "ok": true })))
}

// ── Admin ────────────────────────────────────────────────────────────────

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

#[derive(Deserialize)]
pub struct LogsQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub user_id: Option<String>,
}

/// `GET /v1/admin/download-logs` — admin views download history.
pub async fn admin_logs(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
    Query(q): Query<LogsQuery>,
) -> ApiResult<Json<Value>> {
    let limit = q.limit.unwrap_or(50).min(200);
    let offset = q.offset.unwrap_or(0);

    let (rows, total): (Vec<_>, i64) = if let Some(uid) = &q.user_id {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM download_logs WHERE user_id=$1")
            .bind(uid)
            .fetch_one(&s.db)
            .await?;
        let rows = sqlx::query_as::<_, LogRow>(
            "SELECT id,user_id,user_email,track_title,artist,service,quality,source_url,status,error_message,file_format,file_size_bytes,duration_ms,created_at,completed_at \
             FROM download_logs WHERE user_id=$1 ORDER BY created_at DESC LIMIT $2 OFFSET $3",
        )
        .bind(uid)
        .bind(limit)
        .bind(offset)
        .fetch_all(&s.db)
        .await?;
        (rows, total)
    } else {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM download_logs")
            .fetch_one(&s.db)
            .await?;
        let rows = sqlx::query_as::<_, LogRow>(
            "SELECT id,user_id,user_email,track_title,artist,service,quality,source_url,status,error_message,file_format,file_size_bytes,duration_ms,created_at,completed_at \
             FROM download_logs ORDER BY created_at DESC LIMIT $1 OFFSET $2",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(&s.db)
        .await?;
        (rows, total)
    };

    let items: Vec<Value> = rows.into_iter().map(|r| {
        json!({
            "id": r.id,
            "user_id": r.user_id,
            "user_email": r.user_email,
            "track_title": r.track_title,
            "artist": r.artist,
            "service": r.service,
            "quality": r.quality,
            "source_url": r.source_url,
            "status": r.status,
            "error_message": r.error_message,
            "file_format": r.file_format,
            "file_size_bytes": r.file_size_bytes,
            "duration_ms": r.duration_ms,
            "created_at": r.created_at,
            "completed_at": r.completed_at,
        })
    }).collect();

    Ok(Json(json!({ "logs": items, "total": total })))
}

#[derive(sqlx::FromRow)]
struct LogRow {
    id: i64,
    user_id: String,
    user_email: String,
    track_title: String,
    artist: String,
    service: String,
    quality: String,
    source_url: String,
    status: String,
    error_message: String,
    file_format: String,
    file_size_bytes: i64,
    duration_ms: i64,
    created_at: i64,
    completed_at: i64,
}
