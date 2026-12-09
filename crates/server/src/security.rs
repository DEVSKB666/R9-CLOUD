//! Security monitoring: receives client reports, stores events and screenshots,
//! and serves an admin dashboard view. Screenshots go to R2 (private, presigned).
//!
//! Client endpoints require an authenticated `User`; admin endpoints require
//! `Staff<SecurityManage>`. Every event is linked to the reporting user.

use crate::{
    admin_events,
    error::{ApiError, ApiResult},
    rbac::{self, Perm},
    routes::now,
    AppState,
};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::Row;
use base64::Engine;

// ── R2 storage ──────────────────────────────────────────────────────────────

const R2_PREFIX: &str = "security-screenshots";
const MAX_SCREENSHOT_BYTES: usize = 16 * 1024 * 1024; // 16 MiB

// ── Types ───────────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct ReportPayload {
    /// Client-generated UUID for idempotency.
    pub client_event_id: String,
    pub event_type: String,
    pub severity: String,
    pub details: Value,
    pub machine_id: Option<String>,
    pub os: Option<String>,
    pub arch: Option<String>,
    pub username: Option<String>,
    pub local_ip: Option<String>,
    /// Number of screenshots the client will upload in follow-up requests.
    #[serde(default)]
    pub screenshot_count: i32,
}

#[derive(Debug, Deserialize)]
pub struct EventQuery {
    pub user_id: Option<String>,
    pub event_type: Option<String>,
    pub severity: Option<String>,
    pub machine_id: Option<String>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct ScreenshotUploadQuery {
    pub event_id: String,
    pub monitor_index: Option<i32>,
}

// ── Client endpoints (authenticated user) ───────────────────────────────────

/// `POST /v1/security/report` — Client sends a security event.
pub async fn report(
    State(s): State<AppState>,
    user: crate::auth::User,
    Json(payload): Json<ReportPayload>,
) -> ApiResult<Json<Value>> {
    validate_event_type(&payload.event_type)?;
    validate_severity(&payload.severity)?;
    if payload.client_event_id.len() > 64 || payload.client_event_id.is_empty() {
        return Err(ApiError::bad("Invalid client_event_id"));
    }

    // Idempotency: skip if this client_event_id already recorded.
    let existing: Option<String> = sqlx::query_scalar(
        "SELECT id FROM security_events WHERE id=$1",
    )
    .bind(&payload.client_event_id)
    .fetch_optional(&s.db)
    .await?;
    if existing.is_some() {
        return Ok(Json(json!({"ok": true, "id": payload.client_event_id, "duplicate": true})));
    }

    let ts = now();
    sqlx::query(
        "INSERT INTO security_events (id, user_id, event_type, severity, details, machine_id, ip_address, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8)",
    )
    .bind(&payload.client_event_id)
    .bind(&user.0.sub)
    .bind(&payload.event_type)
    .bind(&payload.severity)
    .bind(json!({
        "details": payload.details,
        "os": payload.os,
        "arch": payload.arch,
        "username": payload.username,
        "local_ip": payload.local_ip,
    }).to_string())
    .bind(&payload.machine_id)
    .bind(&payload.local_ip)
    .bind(ts)
    .execute(&s.db)
    .await?;

    // Fire admin event for real-time SSE.
    let severity_str = payload.severity.clone();
    let event_type_str = payload.event_type.clone();
    if matches!(severity_str.as_str(), "High" | "Critical") {
        let mut tx = s.db.begin().await?;
        let _ = admin_events::emit(
            &mut tx,
            "security.alert",
            "security_event",
            &payload.client_event_id,
            Perm::SecurityManage,
            json!({
                "event_type": event_type_str,
                "severity": severity_str,
                "user_id": user.0.sub,
                "machine_id": payload.machine_id,
            }),
        )
        .await;
        tx.commit().await?;
    }

    Ok(Json(json!({"ok": true, "id": payload.client_event_id})))
}

/// `POST /v1/security/screenshot` — Client uploads a screenshot (JPEG or PNG).
/// Query params: `event_id`, `monitor_index`.
pub async fn upload_screenshot(
    State(s): State<AppState>,
    user: crate::auth::User,
    Query(q): Query<ScreenshotUploadQuery>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    if body.len() > MAX_SCREENSHOT_BYTES || body.len() < 8 {
        return Err(ApiError::bad("Screenshot must be 8 bytes – 16 MiB"));
    }
    // Validate JPEG or PNG magic.
    let is_jpeg = body.starts_with(b"\xFF\xD8");
    let is_png = body.starts_with(b"\x89PNG");
    if !is_jpeg && !is_png {
        return Err(ApiError::bad("Screenshot must be JPEG or PNG"));
    }
    let content_type = if is_jpeg { "image/jpeg" } else { "image/png" };
    let ext = if is_jpeg { "jpg" } else { "png" };

    // Verify the event belongs to this user.
    let owner: Option<String> = sqlx::query_scalar(
        "SELECT user_id FROM security_events WHERE id=$1",
    )
    .bind(&q.event_id)
    .fetch_optional(&s.db)
    .await?;
    match owner {
        Some(uid) if uid == user.0.sub => {}
        Some(_) => return Err(ApiError::forbidden()),
        None => return Err(ApiError::bad("Event not found")),
    }

    let screenshot_id = uuid::Uuid::new_v4().to_string();
    let monitor_index = q.monitor_index.unwrap_or(0);
    let ts = now();
    let sha = hex::encode(Sha256::digest(&body));

    // Try R2 first; fall back to base64 in DB if R2 is not configured.
    let storage_key = if s.config.storage_ready() {
        let key = format!("{R2_PREFIX}/{screenshot_id}.{ext}");
        let put_url = crate::storage::presign(&s.config, "PUT", &key, 120)?;
        let response = s.http
            .put(&put_url)
            .header("content-type", content_type)
            .body(body.to_vec())
            .send()
            .await
            .map_err(|_| ApiError::config("Screenshot storage"))?;
        if !response.status().is_success() {
            return Err(ApiError::config("Screenshot upload failed"));
        }
        key
    } else {
        // Fallback: store as base64 data URL in DB
        let b64 = base64::engine::general_purpose::STANDARD.encode(&body);
        format!("data:{content_type};base64,{b64}")
    };

    sqlx::query(
        "INSERT INTO security_screenshots (id, event_id, monitor_index, file_size, sha256, storage_key, created_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(&screenshot_id)
    .bind(&q.event_id)
    .bind(monitor_index)
    .bind(body.len() as i64)
    .bind(&sha)
    .bind(&storage_key)
    .bind(ts)
    .execute(&s.db)
    .await?;

    Ok(Json(json!({"ok": true, "screenshot_id": screenshot_id})))
}

// ── Admin endpoints (Staff<SecurityManage>) ─────────────────────────────────

/// `GET /v1/admin/security/events` — paginated, filterable event list.
pub async fn events(
    State(s): State<AppState>,
    _staff: rbac::Staff<rbac::perm::SecurityManage>,
    Query(q): Query<EventQuery>,
) -> ApiResult<Json<Value>> {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let offset = q.offset.unwrap_or(0).max(0);

    // Build dynamic WHERE with positional params. Each text filter binds the next
    // positional parameter (${n} where n = binds.len() after the push).
    let mut conditions: Vec<String> = Vec::new();
    let mut binds: Vec<String> = Vec::new();

    if let Some(ref user_id) = q.user_id {
        conditions.push(format!("e.user_id = ${}", binds.len() + 1));
        binds.push(user_id.clone());
    }
    if let Some(ref event_type) = q.event_type {
        conditions.push(format!("e.event_type = ${}", binds.len() + 1));
        binds.push(event_type.clone());
    }
    if let Some(ref severity) = q.severity {
        conditions.push(format!("e.severity = ${}", binds.len() + 1));
        binds.push(severity.clone());
    }
    if let Some(ref machine_id) = q.machine_id {
        conditions.push(format!("e.machine_id = ${}", binds.len() + 1));
        binds.push(machine_id.clone());
    }
    // created_at bounds are i64; inline them so the comparison stays bigint on
    // Postgres (a text-bound parameter errors: bigint >= text has no operator).
    if let Some(start) = q.start {
        conditions.push(format!("e.created_at >= {start}"));
    }
    if let Some(end) = q.end {
        conditions.push(format!("e.created_at <= {end}"));
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conditions.join(" AND "))
    };

    // limit and offset are clamped integers; inline them. Postgres rejects a
    // text-bound LIMIT/OFFSET ("argument of LIMIT must be type bigint").
    let sql = format!(
        "SELECT e.id, e.user_id, e.event_type, e.severity, e.details, e.machine_id, \
         e.ip_address, e.created_at, \
         COALESCE(u.email,'') AS email \
         FROM security_events e \
         LEFT JOIN users u ON u.id = e.user_id \
         {where_clause} \
         ORDER BY e.created_at DESC \
         LIMIT {limit} OFFSET {offset}"
    );

    let mut query = sqlx::query(&sql);
    for b in &binds {
        query = query.bind(b);
    }
    let rows = query.fetch_all(&s.db).await?;

    let mut events = Vec::with_capacity(rows.len());
    for r in &rows {
        let event_id: String = r.try_get("id")?;
        // Fetch screenshots for this event.
        let screenshots = sqlx::query(
            "SELECT id, monitor_index, file_size, storage_key, created_at FROM security_screenshots WHERE event_id=$1 ORDER BY monitor_index"
        )
        .bind(&event_id)
        .fetch_all(&s.db)
        .await?;

        let ss: Vec<Value> = screenshots
            .iter()
            .map(|sr| {
                Ok(json!({
                    "id": sr.try_get::<String, _>("id")?,
                    "monitorIndex": sr.try_get::<i32, _>("monitor_index")?,
                    "fileSize": sr.try_get::<i64, _>("file_size")?,
                    "createdAt": sr.try_get::<i64, _>("created_at")?,
                }))
            })
            .collect::<Result<Vec<_>, sqlx::Error>>()?;

        let details_str: String = r.try_get("details")?;
        let details: Value = serde_json::from_str(&details_str).unwrap_or(json!({}));

        events.push(json!({
            "id": event_id,
            "userId": r.try_get::<Option<String>, _>("user_id")?,
            "email": r.try_get::<String, _>("email")?,
            "eventType": r.try_get::<String, _>("event_type")?,
            "severity": r.try_get::<String, _>("severity")?,
            "details": details,
            "machineId": r.try_get::<Option<String>, _>("machine_id")?,
            "ipAddress": r.try_get::<Option<String>, _>("ip_address")?,
            "createdAt": r.try_get::<i64, _>("created_at")?,
            "screenshots": ss,
        }));
    }

    // Total count for pagination.
    let count_sql = format!(
        "SELECT count(*) FROM security_events e {where_clause}"
    );
    let mut count_query = sqlx::query_scalar::<_, i64>(&count_sql);
    for b in &binds {
        count_query = count_query.bind(b);
    }
    let total: i64 = count_query.fetch_one(&s.db).await.unwrap_or(0);

    Ok(Json(json!({
        "events": events,
        "total": total,
        "limit": limit,
        "offset": offset,
    })))
}

/// `GET /v1/admin/security/stats` — aggregate dashboard numbers.
pub async fn stats(
    State(s): State<AppState>,
    _staff: rbac::Staff<rbac::perm::SecurityManage>,
) -> ApiResult<Json<Value>> {
    let row = sqlx::query(
        "SELECT \
         count(*) AS total, \
         count(DISTINCT user_id) AS unique_users, \
         count(DISTINCT machine_id) AS unique_machines, \
         count(DISTINCT ip_address) AS unique_ips, \
         sum(CASE WHEN severity='Critical' THEN 1 ELSE 0 END) AS critical, \
         sum(CASE WHEN severity='High' THEN 1 ELSE 0 END) AS high, \
         sum(CASE WHEN event_type='DebuggerDetected' THEN 1 ELSE 0 END) AS debugger, \
         sum(CASE WHEN event_type='SuspiciousProcess' THEN 1 ELSE 0 END) AS suspicious_process \
         FROM security_events",
    )
    .fetch_one(&s.db)
    .await?;

    Ok(Json(json!({
        "totalEvents": row.try_get::<i64, _>("total").unwrap_or(0),
        "uniqueUsers": row.try_get::<i64, _>("unique_users").unwrap_or(0),
        "uniqueMachines": row.try_get::<i64, _>("unique_machines").unwrap_or(0),
        "uniqueIps": row.try_get::<i64, _>("unique_ips").unwrap_or(0),
        "criticalCount": row.try_get::<i64, _>("critical").unwrap_or(0),
        "highCount": row.try_get::<i64, _>("high").unwrap_or(0),
        "debuggerCount": row.try_get::<i64, _>("debugger").unwrap_or(0),
        "suspiciousProcessCount": row.try_get::<i64, _>("suspicious_process").unwrap_or(0),
    })))
}

/// `GET /v1/admin/security/screenshot/{id}` — presigned R2 URL or data URL for a screenshot.
pub async fn screenshot_url(
    State(s): State<AppState>,
    _staff: rbac::Staff<rbac::perm::SecurityManage>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let key: Option<String> = sqlx::query_scalar(
        "SELECT storage_key FROM security_screenshots WHERE id=$1",
    )
    .bind(&id)
    .fetch_optional(&s.db)
    .await?;
    let key = key.ok_or_else(|| ApiError::bad("Screenshot not found"))?;

    // base64 fallback: storage_key เริ่มด้วย "data:" → return ตรง
    if key.starts_with("data:") {
        return Ok(Json(json!({"url": key})));
    }

    let url = crate::storage::presign(&s.config, "GET", &key, 300)?;
    Ok(Json(json!({"url": url})))
}

/// `GET /v1/admin/security/users` — per-user activity summary.
pub async fn users_summary(
    State(s): State<AppState>,
    _staff: rbac::Staff<rbac::perm::SecurityManage>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT e.user_id, COALESCE(u.email,'') AS email, \
         count(*) AS event_count, \
         count(DISTINCT e.machine_id) AS machine_count, \
         count(DISTINCT e.ip_address) AS ip_count, \
         sum(CASE WHEN e.severity IN ('High','Critical') THEN 1 ELSE 0 END) AS alert_count, \
         min(e.created_at) AS first_seen, \
         max(e.created_at) AS last_seen \
         FROM security_events e \
         LEFT JOIN users u ON u.id = e.user_id \
         GROUP BY e.user_id, u.email \
         ORDER BY last_seen DESC \
         LIMIT 500",
    )
    .fetch_all(&s.db)
    .await?;

    let users: Vec<Value> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "userId": r.try_get::<Option<String>, _>("user_id")?,
                "email": r.try_get::<String, _>("email")?,
                "eventCount": r.try_get::<i64, _>("event_count")?,
                "machineCount": r.try_get::<i64, _>("machine_count")?,
                "ipCount": r.try_get::<i64, _>("ip_count")?,
                "alertCount": r.try_get::<i64, _>("alert_count")?,
                "firstSeen": r.try_get::<i64, _>("first_seen")?,
                "lastSeen": r.try_get::<i64, _>("last_seen")?,
            }))
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;

    Ok(Json(json!({"users": users})))
}

/// `GET /v1/admin/security/timeline/{user_id}` — event timeline for one user.
pub async fn user_timeline(
    State(s): State<AppState>,
    _staff: rbac::Staff<rbac::perm::SecurityManage>,
    Path(user_id): Path<String>,
) -> ApiResult<Json<Value>> {
    let rows = sqlx::query(
        "SELECT e.id, e.event_type, e.severity, e.details, e.machine_id, e.ip_address, e.created_at, \
         (SELECT count(*) FROM security_screenshots ss WHERE ss.event_id = e.id) AS screenshot_count \
         FROM security_events e \
         WHERE e.user_id = $1 \
         ORDER BY e.created_at DESC \
         LIMIT 200",
    )
    .bind(&user_id)
    .fetch_all(&s.db)
    .await?;

    let events: Vec<Value> = rows
        .iter()
        .map(|r| {
            let details_str: String = r.try_get("details").unwrap_or_default();
            let details: Value = serde_json::from_str(&details_str).unwrap_or(json!({}));
            Ok(json!({
                "id": r.try_get::<String, _>("id")?,
                "eventType": r.try_get::<String, _>("event_type")?,
                "severity": r.try_get::<String, _>("severity")?,
                "details": details,
                "machineId": r.try_get::<Option<String>, _>("machine_id")?,
                "ipAddress": r.try_get::<Option<String>, _>("ip_address")?,
                "createdAt": r.try_get::<i64, _>("created_at")?,
                "screenshotCount": r.try_get::<i64, _>("screenshot_count")?,
            }))
        })
        .collect::<Result<Vec<_>, sqlx::Error>>()?;

    Ok(Json(json!({"userId": user_id, "events": events})))
}

// ── Validation ──────────────────────────────────────────────────────────────

fn validate_event_type(t: &str) -> ApiResult<()> {
    const VALID: &[&str] = &[
        "DebuggerDetected",
        "SuspiciousProcess",
        "TamperAttempt",
        "MemoryScanDetected",
        "ApplicationStart",
        "ApplicationExit",
        "ScreenshotCaptured",
        "PeriodicCheck",
    ];
    if !VALID.contains(&t) {
        return Err(ApiError::bad("Invalid event_type"));
    }
    Ok(())
}

fn validate_severity(s: &str) -> ApiResult<()> {
    if !["Low", "Medium", "High", "Critical"].contains(&s) {
        return Err(ApiError::bad("Invalid severity"));
    }
    Ok(())
}

// ── Router ──────────────────────────────────────────────────────────────────

pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};

    axum::Router::new()
        // Client endpoints (any authenticated user).
        .route("/v1/security/report", post(report))
        // screenshot route อยู่ใน lib.rs เพราะต้องตั้ง body limit แยก
        // Admin endpoints (Staff<SecurityManage>).
        .route("/v1/admin/security/events", get(events))
        .route("/v1/admin/security/stats", get(stats))
        .route("/v1/admin/security/screenshot/{id}", get(screenshot_url))
        .route("/v1/admin/security/users", get(users_summary))
        .route("/v1/admin/security/timeline/{user_id}", get(user_timeline))
}
