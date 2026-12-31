//! Admin Web module endpoints built on existing tables: overview, accounts, jobs,
//! library health, storage, analytics, notifications, settings, backups,
//! releases, plugin catalog and featured packs.
//!
//! Rules kept throughout: real data only (counts start when the data starts),
//! every mutation audited, secrets never leave the server.
use crate::{
    admin::{audit, reason},
    admin_events,
    error::{ApiError, ApiResult},
    rbac::{perm, AnyStaff, Perm, Staff},
    routes::now,
    AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::{collections::HashMap, time::Duration};

const DAY_MS: i64 = 86_400_000;

fn uuid_ok(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok()
}

async fn scalar(s: &AppState, sql: &str) -> ApiResult<i64> {
    Ok(sqlx::query_scalar::<_, Option<i64>>(sql).fetch_one(&s.db).await?.unwrap_or(0))
}

async fn scalar_between(s: &AppState, sql: &str, from: i64, to: i64) -> ApiResult<i64> {
    Ok(sqlx::query_scalar::<_, Option<i64>>(sql).bind(from).bind(to).fetch_one(&s.db).await?.unwrap_or(0))
}

#[derive(Deserialize)]
pub struct Range {
    from: Option<i64>,
    to: Option<i64>,
}
impl Range {
    /// Defaults to the last 7 days; at most one year.
    fn resolve(&self) -> ApiResult<(i64, i64)> {
        let to = self.to.unwrap_or_else(now);
        let from = self.from.unwrap_or(to - 7 * DAY_MS);
        if from >= to || to - from > 366 * DAY_MS {
            return Err(ApiError::bad("Choose a range of up to one year"));
        }
        Ok((from, to))
    }
}

// ------------------------------------------------------------ usage capture

/// Record one usage event without slowing or failing the request.
pub fn record_usage(s: &AppState, user: &str, kind: &'static str, sample: &str, headers: &HeaderMap) {
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let platform = platform_of(ua);
    let country = headers
        .get("cf-ipcountry")
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() == 2 && v.bytes().all(|b| b.is_ascii_alphabetic()))
        .unwrap_or("")
        .to_ascii_uppercase();
    let (s, user, sample) = (s.clone(), user.to_owned(), sample.to_owned());
    tokio::spawn(async move {
        let result = sqlx::query("INSERT INTO usage_events(id,user_id,kind,sample_id,pack_id,platform,country,created_at) VALUES($1,$2,$3,$4,COALESCE((SELECT pack_id FROM samples WHERE id=$4),''),$5,$6,$7)")
            .bind(uuid::Uuid::new_v4().to_string())
            .bind(&user)
            .bind(kind)
            .bind(&sample)
            .bind(platform)
            .bind(&country)
            .bind(now())
            .execute(&s.db)
            .await;
        if let Err(error) = result {
            tracing::debug!(%error, "usage event not recorded");
        }
    });
}

pub fn platform_of(ua: &str) -> &'static str {
    let lower = ua.to_ascii_lowercase();
    if lower.contains("windows") {
        "windows"
    } else if lower.contains("mac os") || lower.contains("macintosh") || lower.contains("darwin") {
        "macos"
    } else if lower.contains("linux") {
        "linux"
    } else if lower.is_empty() {
        ""
    } else {
        "other"
    }
}

// ------------------------------------------------------------ overview

/// `GET /v1/admin/overview?from&to`: headline counts with the previous period.
pub async fn overview(State(s): State<AppState>, _: Staff<perm::Read>, Query(range): Query<Range>) -> ApiResult<Json<Value>> {
    let (from, to) = range.resolve()?;
    let span = to - from;
    let secs = chrono::Utc::now().timestamp();
    let period = |sql: &'static str| {
        let s = s.clone();
        async move {
            let current = scalar_between(&s, sql, from, to).await?;
            let previous = scalar_between(&s, sql, from - span, from).await?;
            ApiResult::Ok(json!({"value": current, "previous": previous}))
        }
    };
    let (streams, downloads, logins, new_users, active_users) = tokio::try_join!(
        period("SELECT count(*) FROM usage_events WHERE kind='stream' AND created_at>=$1 AND created_at<$2"),
        period("SELECT count(*) FROM usage_events WHERE kind='download' AND created_at>=$1 AND created_at<$2"),
        period("SELECT count(*) FROM usage_events WHERE kind='login' AND created_at>=$1 AND created_at<$2"),
        period("SELECT count(*) FROM users WHERE created_at>=$1 AND created_at<$2"),
        period("SELECT count(DISTINCT user_id) FROM usage_events WHERE created_at>=$1 AND created_at<$2"),
    )?;
    let online: i64 = sqlx::query_scalar::<_, Option<i64>>("SELECT count(DISTINCT user_id) FROM login_sessions WHERE last_seen_at>=$1 AND expires_at>=$2")
        .bind(secs - 600)
        .bind(secs)
        .fetch_one(&s.db)
        .await?
        .unwrap_or(0);
    let sessions: i64 = sqlx::query_scalar::<_, Option<i64>>("SELECT count(*) FROM login_sessions WHERE expires_at>=$1")
        .bind(secs)
        .fetch_one(&s.db)
        .await?
        .unwrap_or(0);
    // A grant lives 120 s: grants in the last two minutes approximate open streams.
    let streaming: i64 = sqlx::query_scalar::<_, Option<i64>>("SELECT count(DISTINCT user_id) FROM usage_events WHERE kind='stream' AND created_at>=$1")
        .bind(now() - 120_000)
        .fetch_one(&s.db)
        .await?
        .unwrap_or(0);
    let failed_jobs = scalar(&s, "SELECT count(*) FROM source_jobs WHERE state='failed'").await?;
    let data_since: Option<i64> = sqlx::query_scalar("SELECT MIN(created_at) FROM usage_events").fetch_one(&s.db).await?;
    Ok(Json(json!({
        "range": {"from": from, "to": to},
        "users": {
            "total": scalar(&s, "SELECT count(*) FROM users").await?,
            "active": scalar(&s, "SELECT count(*) FROM users WHERE status='active'").await?,
            "pending": scalar(&s, "SELECT count(*) FROM users WHERE status='pending'").await?,
            "suspended": scalar(&s, "SELECT count(*) FROM users WHERE status='suspended'").await?,
            "online": online,
            "new": new_users,
            "activeInRange": active_users,
        },
        "sessions": {"active": sessions, "streaming": streaming},
        "catalog": {
            "samples": scalar(&s, "SELECT count(*) FROM samples").await?,
            "publishedSamples": scalar(&s, "SELECT count(*) FROM samples WHERE status='published'").await?,
            "packs": scalar(&s, "SELECT count(*) FROM packs").await?,
            "publishedPacks": scalar(&s, "SELECT count(*) FROM packs WHERE status='published'").await?,
            "storedBytes": scalar(&s, "SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM samples").await?,
        },
        "usage": {"streams": streams, "downloads": downloads, "logins": logins, "dataSince": data_since},
        "jobs": {"failed": failed_jobs, "queued": scalar(&s, "SELECT count(*) FROM source_jobs WHERE state IN ('queued','retry')").await?},
        "api": s.request_stats.summary(),
    })))
}

// ------------------------------------------------------------ accounts

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountQuery {
    q: Option<String>,
    status: Option<String>,
    staff: Option<bool>,
    sort: Option<String>,
    offset: Option<i64>,
    limit: Option<i64>,
}

/// `GET /v1/admin/accounts`: server-side search, filter, sort and paging.
pub async fn accounts(State(s): State<AppState>, _: Staff<perm::UsersRead>, Query(q): Query<AccountQuery>) -> ApiResult<Json<Value>> {
    let mut filters = String::from(" WHERE 1=1");
    let mut binds: Vec<String> = Vec::new();
    if let Some(text) = q.q.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        if text.chars().count() > 120 || text.chars().any(char::is_control) {
            return Err(ApiError::bad("Search is too long"));
        }
        binds.push(format!("%{}%", text.to_lowercase()));
        filters.push_str(&format!(" AND (lower(u.email) LIKE ${n} OR u.id LIKE ${n})", n = binds.len()));
    }
    if let Some(status) = q.status.as_deref().filter(|v| ["active", "pending", "suspended"].contains(v)) {
        binds.push(status.to_owned());
        filters.push_str(&format!(" AND u.status=${}", binds.len()));
    }
    if let Some(staff) = q.staff {
        binds.push(s.config.owner_user_id.clone());
        filters.push_str(&if staff {
            format!(" AND (m.role IS NOT NULL OR u.id=${})", binds.len())
        } else {
            format!(" AND m.role IS NULL AND u.id<>${}", binds.len())
        });
    }
    let order = match q.sort.as_deref() {
        Some("email") => "u.email ASC",
        Some("oldest") => "u.created_at ASC",
        Some("lastSeen") => "last_seen DESC",
        _ => "u.created_at DESC",
    };
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset = q.offset.unwrap_or(0).clamp(0, 1_000_000);
    let base = format!("FROM users u LEFT JOIN admin_members m ON m.user_id=u.id LEFT JOIN wallets w ON w.user_id=u.id{filters}");
    let count_sql = format!("SELECT count(*) {base}");
    let mut count = sqlx::query_scalar::<_, i64>(&count_sql);
    for b in &binds {
        count = count.bind(b.as_str());
    }
    let total = count.fetch_one(&s.db).await?;
    let sql = format!("SELECT u.id,u.email,u.status,u.created_at,m.role,COALESCE(w.balance,0) AS balance,(SELECT MAX(last_seen_at) FROM login_sessions l WHERE l.user_id=u.id) AS last_seen,(SELECT count(*) FROM login_sessions l WHERE l.user_id=u.id AND l.expires_at>={}) AS sessions {base} ORDER BY {order} LIMIT {limit} OFFSET {offset}", chrono::Utc::now().timestamp());
    let mut query = sqlx::query(&sql);
    for b in &binds {
        query = query.bind(b.as_str());
    }
    let rows = query.fetch_all(&s.db).await?;
    let owner = &s.config.owner_user_id;
    let accounts = rows
        .iter()
        .map(|r| -> ApiResult<Value> {
            let id: String = r.try_get("id")?;
            let role = if &id == owner { Some("owner".to_owned()) } else { r.try_get::<Option<String>, _>("role")? };
            Ok(json!({
                "id": id,
                "email": r.try_get::<String, _>("email")?,
                "status": r.try_get::<String, _>("status")?,
                "createdAt": r.try_get::<i64, _>("created_at")?,
                "staffRole": role,
                "credits": r.try_get::<i64, _>("balance")?,
                "lastSeenAt": r.try_get::<Option<i64>, _>("last_seen")?.map(|v| v * 1000),
                "activeSessions": r.try_get::<i64, _>("sessions")?,
            }))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    Ok(Json(json!({"accounts": accounts, "total": total, "offset": offset, "limit": limit})))
}

/// `GET /v1/admin/accounts/{id}`: profile, sessions, sign-ins and recent activity.
pub async fn account(State(s): State<AppState>, _: Staff<perm::UsersRead>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    if !uuid_ok(&id) {
        return Err(ApiError::bad("Invalid account ID"));
    }
    let row = sqlx::query("SELECT u.id,u.email,u.status,u.created_at,COALESCE(w.balance,0) AS balance,m.role FROM users u LEFT JOIN wallets w ON w.user_id=u.id LEFT JOIN admin_members m ON m.user_id=u.id WHERE u.id=$1")
        .bind(&id)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let secs = chrono::Utc::now().timestamp();
    let sessions = sqlx::query("SELECT token_hash,client_kind,user_agent,created_at,last_seen_at,expires_at,mfa_at FROM login_sessions WHERE user_id=$1 AND expires_at>=$2 ORDER BY COALESCE(last_seen_at,0) DESC LIMIT 50")
        .bind(&id)
        .bind(secs)
        .fetch_all(&s.db)
        .await?
        .iter()
        .map(|r| -> ApiResult<Value> {
            let hash: String = r.try_get("token_hash")?;
            let ua = r.try_get::<Option<String>, _>("user_agent")?.unwrap_or_default();
            Ok(json!({
                "id": &hash[..16],
                "clientKind": r.try_get::<Option<String>, _>("client_kind")?.unwrap_or_else(|| "desktop".into()),
                "platform": platform_of(&ua),
                "userAgent": ua,
                "createdAt": r.try_get::<Option<i64>, _>("created_at")?.map(|v| v * 1000),
                "lastSeenAt": r.try_get::<Option<i64>, _>("last_seen_at")?.map(|v| v * 1000),
                "expiresAt": r.try_get::<i64, _>("expires_at")? * 1000,
                "mfa": r.try_get::<Option<i64>, _>("mfa_at")?.is_some(),
            }))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let logins = sqlx::query("SELECT kind,ok,client_kind,user_agent,detail,created_at FROM auth_events WHERE user_id=$1 ORDER BY created_at DESC LIMIT 50")
        .bind(&id)
        .fetch_all(&s.db)
        .await?
        .iter()
        .map(|r| -> ApiResult<Value> {
            Ok(json!({"kind": r.try_get::<String, _>("kind")?, "ok": r.try_get::<i64, _>("ok")? != 0, "clientKind": r.try_get::<String, _>("client_kind")?,
                "platform": platform_of(&r.try_get::<String, _>("user_agent")?), "detail": r.try_get::<String, _>("detail")?, "createdAt": r.try_get::<i64, _>("created_at")?}))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let activity = sqlx::query("SELECT e.kind,e.sample_id,e.created_at,s.name FROM usage_events e LEFT JOIN samples s ON s.id=e.sample_id WHERE e.user_id=$1 AND e.kind IN ('stream','download') ORDER BY e.created_at DESC LIMIT 50")
        .bind(&id)
        .fetch_all(&s.db)
        .await?
        .iter()
        .map(|r| -> ApiResult<Value> {
            Ok(json!({"kind": r.try_get::<String, _>("kind")?, "sampleId": r.try_get::<String, _>("sample_id")?, "sampleName": r.try_get::<Option<String>, _>("name")?, "createdAt": r.try_get::<i64, _>("created_at")?}))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    let licenses: i64 = sqlx::query_scalar("SELECT count(*) FROM licenses WHERE user_id=$1").bind(&id).fetch_one(&s.db).await?;
    let role = if id == s.config.owner_user_id { Some("owner".to_owned()) } else { row.try_get::<Option<String>, _>("role")? };
    Ok(Json(json!({
        "account": {
            "id": id,
            "email": row.try_get::<String, _>("email")?,
            "status": row.try_get::<String, _>("status")?,
            "createdAt": row.try_get::<i64, _>("created_at")?,
            "credits": row.try_get::<i64, _>("balance")?,
            "staffRole": role,
            "licenses": licenses,
        },
        "sessions": sessions,
        "signIns": logins,
        "activity": activity,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BulkAccounts {
    ids: Vec<String>,
    action: String,
    reason: String,
}

/// `POST /v1/admin/accounts/bulk`: suspend, activate or sign out up to 200 accounts.
/// Staff accounts and the Owner are skipped; manage them from Security.
pub async fn accounts_bulk(
    State(s): State<AppState>,
    Staff(actor, ..): Staff<perm::UsersWrite>,
    Json(input): Json<BulkAccounts>,
) -> ApiResult<Json<Value>> {
    reason(&input.reason)?;
    if input.ids.is_empty() || input.ids.len() > 200 || input.ids.iter().any(|id| !uuid_ok(id)) {
        return Err(ApiError::bad("Choose 1–200 accounts"));
    }
    let status = match input.action.as_str() {
        "suspend" => Some("suspended"),
        "activate" => Some("active"),
        "logout" => None,
        _ => return Err(ApiError::bad("Unknown bulk action")),
    };
    let mut changed = Vec::new();
    let mut skipped = Vec::new();
    let mut tx = s.db.begin().await?;
    for id in &input.ids {
        let staff = id == &s.config.owner_user_id
            || sqlx::query_scalar::<_, String>("SELECT role FROM admin_members WHERE user_id=$1").bind(id).fetch_optional(&mut *tx).await?.is_some();
        let before: Option<String> = sqlx::query_scalar("SELECT status FROM users WHERE id=$1").bind(id).fetch_optional(&mut *tx).await?;
        let Some(before) = before.filter(|_| !staff) else {
            skipped.push(id.clone());
            continue;
        };
        match status {
            Some(status) => {
                if before == status {
                    continue;
                }
                sqlx::query("UPDATE users SET status=$1 WHERE id=$2").bind(status).bind(id).execute(&mut *tx).await?;
                if status == "suspended" {
                    sqlx::query("DELETE FROM login_sessions WHERE user_id=$1").bind(id).execute(&mut *tx).await?;
                }
                audit(&mut tx, &actor.sub, "account.status", id, json!({"status": before}), json!({"status": status, "bulk": true}), &input.reason).await?;
            }
            None => {
                sqlx::query("DELETE FROM login_sessions WHERE user_id=$1").bind(id).execute(&mut *tx).await?;
                audit(&mut tx, &actor.sub, "session.revoke_all", id, json!({}), json!({"bulk": true}), &input.reason).await?;
            }
        }
        changed.push(id.clone());
    }
    tx.commit().await?;
    Ok(Json(json!({"changed": changed, "skipped": skipped})))
}

// ------------------------------------------------------------ jobs

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobQuery {
    kind: Option<String>,
    state: Option<String>,
    q: Option<String>,
    cursor: Option<String>,
    limit: Option<i64>,
}

fn safe_token(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && value.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c))
}

/// `GET /v1/admin/jobs`: the background queue, newest-scheduled last, cursor by id.
pub async fn jobs(State(s): State<AppState>, _: Staff<perm::Read>, Query(q): Query<JobQuery>) -> ApiResult<Json<Value>> {
    let mut sql = String::from("SELECT j.id,j.kind,j.state,j.attempts,j.next_attempt,j.error,j.payload,l.owner,l.expires_at FROM source_jobs j LEFT JOIN source_job_leases l ON l.job_id=j.id WHERE 1=1");
    let mut binds: Vec<String> = Vec::new();
    if let Some(kind) = q.kind.filter(|k| safe_token(k, 40)) {
        binds.push(kind);
        sql.push_str(&format!(" AND j.kind=${}", binds.len()));
    }
    match q.state.as_deref() {
        Some("running") => sql.push_str(&format!(" AND l.expires_at>={}", now())),
        Some(state) if ["queued", "retry", "failed", "complete", "cancelled"].contains(&state) => {
            binds.push(state.to_owned());
            sql.push_str(&format!(" AND j.state=${}", binds.len()));
        }
        _ => {}
    }
    if let Some(text) = q.q.filter(|t| safe_token(t, 120)) {
        binds.push(format!("%{text}%"));
        sql.push_str(&format!(" AND j.id LIKE ${}", binds.len()));
    }
    if let Some(cursor) = q.cursor.filter(|c| c.len() <= 300) {
        binds.push(cursor);
        sql.push_str(&format!(" AND j.id>${}", binds.len()));
    }
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    sql.push_str(&format!(" ORDER BY j.id LIMIT {}", limit + 1));
    let mut query = sqlx::query(&sql);
    for b in &binds {
        query = query.bind(b.as_str());
    }
    let rows = query.fetch_all(&s.db).await?;
    let at = now();
    let mut list = Vec::new();
    for r in rows.iter().take(limit as usize) {
        let lease: Option<i64> = r.try_get("expires_at")?;
        let state: String = r.try_get("state")?;
        let payload: String = r.try_get("payload")?;
        list.push(json!({
            "id": r.try_get::<String, _>("id")?,
            "kind": r.try_get::<String, _>("kind")?,
            "state": if lease.is_some_and(|l| l >= at) && state != "complete" { "running".to_owned() } else { state },
            "attempts": r.try_get::<i64, _>("attempts")?,
            "nextAttempt": r.try_get::<i64, _>("next_attempt")?,
            "error": r.try_get::<String, _>("error")?,
            "payload": payload.chars().take(300).collect::<String>(),
            "leaseExpiresAt": lease,
        }));
    }
    let next = if rows.len() as i64 > limit { list.last().map(|v| v["id"].clone()).unwrap_or(Value::Null) } else { Value::Null };
    Ok(Json(json!({"jobs": list, "nextCursor": next})))
}

/// `GET /v1/admin/jobs/stats`: counts per kind and state.
pub async fn job_stats(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT kind,state,count(*) AS n FROM source_jobs GROUP BY kind,state").fetch_all(&s.db).await?;
    let running: i64 = sqlx::query_scalar::<_, Option<i64>>("SELECT count(*) FROM source_job_leases WHERE expires_at>=$1").bind(now()).fetch_one(&s.db).await?.unwrap_or(0);
    let mut kinds: HashMap<String, serde_json::Map<String, Value>> = HashMap::new();
    for r in rows {
        kinds.entry(r.try_get("kind")?).or_default().insert(r.try_get("state")?, json!(r.try_get::<i64, _>("n")?));
    }
    let mut list: Vec<Value> = kinds.into_iter().map(|(k, v)| json!({"kind": k, "states": v})).collect();
    list.sort_by(|a, b| a["kind"].as_str().cmp(&b["kind"].as_str()));
    Ok(Json(json!({"kinds": list, "running": running})))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JobAction {
    #[serde(default)]
    reason: String,
}

/// `POST /v1/admin/jobs/{id}/{retry|cancel}`. Idempotent: a repeat changes nothing
/// and reports `changed: false`. Running jobs cannot be cancelled mid-flight.
pub async fn job_action(
    State(s): State<AppState>,
    headers: HeaderMap,
    Staff(actor, ..): Staff<perm::JobsManage>,
    Path((id, action)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> ApiResult<Json<Value>> {
    if id.len() > 300 || id.chars().any(char::is_control) {
        return Err(ApiError::bad("Invalid job"));
    }
    let key = headers.get("idempotency-key").and_then(|v| v.to_str().ok()).filter(|k| k.len() <= 100).unwrap_or("");
    // The body is optional: an empty request retries/cancels with a default reason.
    let note = if body.is_empty() {
        String::new()
    } else {
        serde_json::from_slice::<JobAction>(&body).map_err(|_| ApiError::bad("Invalid request"))?.reason
    };
    let mut tx = s.db.begin().await?;
    let state: String = sqlx::query_scalar("SELECT state FROM source_jobs WHERE id=$1").bind(&id).fetch_optional(&mut *tx).await?.ok_or_else(ApiError::not_found)?;
    let running = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM source_job_leases WHERE job_id=$1 AND expires_at>=$2").bind(&id).bind(now()).fetch_one(&mut *tx).await? > 0;
    let changed = match action.as_str() {
        "retry" => sqlx::query("UPDATE source_jobs SET state='queued',attempts=0,next_attempt=0,error='' WHERE id=$1 AND state IN ('failed','cancelled','retry')").bind(&id).execute(&mut *tx).await?.rows_affected(),
        "cancel" => {
            if running {
                return Err(ApiError::conflict("This job is running. It will finish or fail on its own; cancel it afterwards."));
            }
            sqlx::query("UPDATE source_jobs SET state='cancelled',error='Cancelled by staff' WHERE id=$1 AND state IN ('queued','retry')").bind(&id).execute(&mut *tx).await?.rows_affected()
        }
        _ => return Err(ApiError::bad("Unknown job action")),
    };
    if changed > 0 {
        let why = if note.trim().len() >= 8 { note.clone() } else { format!("Job {action} from Admin Web") };
        audit(&mut tx, &actor.sub, &format!("job.{action}"), &id, json!({"state": state}), json!({"idempotencyKey": key}), &why).await?;
    }
    tx.commit().await?;
    if changed > 0 {
        s.sources.wake.notify_one();
    }
    Ok(Json(json!({"ok": true, "changed": changed > 0, "previousState": state})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BulkJobs {
    kind: String,
    action: String,
    reason: String,
}

/// `POST /v1/admin/jobs/bulk`: retry every failed job, or cancel every queued job, of one kind.
pub async fn jobs_bulk(State(s): State<AppState>, Staff(actor, ..): Staff<perm::JobsManage>, Json(input): Json<BulkJobs>) -> ApiResult<Json<Value>> {
    reason(&input.reason)?;
    if !safe_token(&input.kind, 40) {
        return Err(ApiError::bad("Invalid job kind"));
    }
    let sql = match input.action.as_str() {
        "retry-failed" => "UPDATE source_jobs SET state='queued',attempts=0,next_attempt=0,error='' WHERE kind=$1 AND state='failed'",
        "cancel-queued" => "UPDATE source_jobs SET state='cancelled',error='Cancelled by staff' WHERE kind=$1 AND state IN ('queued','retry') AND NOT EXISTS(SELECT 1 FROM source_job_leases l WHERE l.job_id=source_jobs.id AND l.expires_at>=$2)",
        _ => return Err(ApiError::bad("Unknown bulk action")),
    };
    let mut tx = s.db.begin().await?;
    let mut query = sqlx::query(sql).bind(&input.kind);
    if input.action == "cancel-queued" {
        query = query.bind(now());
    }
    let n = query.execute(&mut *tx).await?.rows_affected();
    audit(&mut tx, &actor.sub, &format!("job.bulk.{}", input.action), &input.kind, json!({}), json!({"jobs": n}), &input.reason).await?;
    tx.commit().await?;
    s.sources.wake.notify_one();
    Ok(Json(json!({"ok": true, "jobs": n})))
}

// ------------------------------------------------------------ library health

#[derive(Deserialize)]
pub struct IssueQuery {
    r#type: Option<String>,
    offset: Option<i64>,
}

/// `GET /v1/admin/library/issues?type=summary|duplicate|failed|corrupt|missing`.
pub async fn library_issues(State(s): State<AppState>, _: Staff<perm::Read>, Query(q): Query<IssueQuery>) -> ApiResult<Json<Value>> {
    let offset = q.offset.unwrap_or(0).clamp(0, 100_000);
    const DUP: &str = "FROM samples WHERE sha256<>'' GROUP BY sha256 HAVING count(*)>1";
    const FAILED: &str = "FROM source_jobs j WHERE j.state='failed' AND j.kind IN ('derive-v1','preview','waveform-v3')";
    const CORRUPT: &str = "FROM samples s WHERE s.analysis_state='failed'";
    const MISSING: &str = "FROM samples s LEFT JOIN source_assets a ON a.sample_id=s.id WHERE s.status='published' AND a.sample_id IS NULL AND s.object_key=''";
    match q.r#type.as_deref().unwrap_or("summary") {
        "summary" => Ok(Json(json!({
            "duplicateGroups": scalar(&s, &format!("SELECT count(*) FROM (SELECT sha256 {DUP}) d")).await?,
            "failedProcessing": scalar(&s, &format!("SELECT count(*) {FAILED}")).await?,
            "corrupt": scalar(&s, &format!("SELECT count(*) {CORRUPT}")).await?,
            "missingSource": scalar(&s, &format!("SELECT count(*) {MISSING}")).await?,
        }))),
        "duplicate" => {
            let rows = sqlx::query(&format!("SELECT sha256,count(*) AS n,MIN(name) AS name,CAST(SUM(bytes) AS BIGINT) AS bytes {DUP} ORDER BY n DESC, sha256 LIMIT 100 OFFSET {offset}")).fetch_all(&s.db).await?;
            let mut groups = Vec::new();
            for r in rows {
                let sha: String = r.try_get("sha256")?;
                let members = sqlx::query("SELECT s.id,s.name,s.pack_id,s.status,p.title FROM samples s LEFT JOIN packs p ON p.id=s.pack_id WHERE s.sha256=$1 LIMIT 20")
                    .bind(&sha)
                    .fetch_all(&s.db)
                    .await?
                    .iter()
                    .map(|m| -> ApiResult<Value> {
                        Ok(json!({"id": m.try_get::<String, _>("id")?, "name": m.try_get::<String, _>("name")?, "packId": m.try_get::<Option<String>, _>("pack_id")?, "packTitle": m.try_get::<Option<String>, _>("title")?, "status": m.try_get::<String, _>("status")?}))
                    })
                    .collect::<ApiResult<Vec<_>>>()?;
                groups.push(json!({"sha256": sha, "count": r.try_get::<i64, _>("n")?, "name": r.try_get::<String, _>("name")?, "samples": members}));
            }
            Ok(Json(json!({"items": groups})))
        }
        "failed" => {
            let rows = sqlx::query(&format!("SELECT j.id,j.kind,j.error,j.attempts,j.payload {FAILED} ORDER BY j.id LIMIT 100 OFFSET {offset}")).fetch_all(&s.db).await?;
            let items = rows.iter().map(|r| -> ApiResult<Value> {
                Ok(json!({"jobId": r.try_get::<String, _>("id")?, "kind": r.try_get::<String, _>("kind")?, "error": r.try_get::<String, _>("error")?, "attempts": r.try_get::<i64, _>("attempts")?, "payload": r.try_get::<String, _>("payload")?.chars().take(200).collect::<String>()}))
            }).collect::<ApiResult<Vec<_>>>()?;
            Ok(Json(json!({"items": items})))
        }
        kind @ ("corrupt" | "missing") => {
            let from = if kind == "corrupt" { CORRUPT } else { MISSING };
            let rows = sqlx::query(&format!("SELECT s.id,s.name,s.pack_id,s.status {from} ORDER BY s.id LIMIT 100 OFFSET {offset}")).fetch_all(&s.db).await?;
            let items = rows.iter().map(|r| -> ApiResult<Value> {
                Ok(json!({"id": r.try_get::<String, _>("id")?, "name": r.try_get::<String, _>("name")?, "packId": r.try_get::<Option<String>, _>("pack_id")?, "status": r.try_get::<String, _>("status")?}))
            }).collect::<ApiResult<Vec<_>>>()?;
            Ok(Json(json!({"items": items})))
        }
        _ => Err(ApiError::bad("Unknown issue type")),
    }
}

/// `POST /v1/admin/library/reindex`: rescan every Drive source.
pub async fn library_reindex(State(s): State<AppState>, Staff(actor, ..): Staff<perm::SourcesManage>, Json(input): Json<crate::admin::ReasonInput>) -> ApiResult<Json<Value>> {
    reason(input.reason())?;
    let roots = s.sources.catalog.roots()?;
    for root in &roots {
        s.sources.catalog.update_root_audited(&root.id, "rescan", &actor.sub)?;
    }
    s.sources.wake.notify_one();
    crate::admin::audit_now(&s, &actor.sub, "sources.rescan_all", "library", json!({"sources": roots.len()}), input.reason()).await?;
    Ok(Json(json!({"ok": true, "sources": roots.len()})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reanalyze {
    sample_ids: Vec<String>,
    reason: String,
}

/// `POST /v1/admin/library/reanalyze`: requeue preview, waveform and derive work for sounds.
pub async fn library_reanalyze(State(s): State<AppState>, Staff(actor, ..): Staff<perm::JobsManage>, Json(input): Json<Reanalyze>) -> ApiResult<Json<Value>> {
    reason(&input.reason)?;
    if input.sample_ids.is_empty() || input.sample_ids.len() > 500 || input.sample_ids.iter().any(|id| !(uuid_ok(id) || r9_cloud_library::cloud::valid_sha(id))) {
        return Err(ApiError::bad("Choose 1–500 sounds"));
    }
    let mut tx = s.db.begin().await?;
    let mut requeued = 0;
    for id in &input.sample_ids {
        requeued += sqlx::query("UPDATE source_jobs SET state='queued',attempts=0,next_attempt=0,error='' WHERE kind IN ('derive-v1','preview','waveform-v3') AND (payload=$1 OR id LIKE $2) AND NOT EXISTS(SELECT 1 FROM source_job_leases l WHERE l.job_id=source_jobs.id AND l.expires_at>=$3)")
            .bind(id)
            .bind(format!("%:{id}:%"))
            .bind(now())
            .execute(&mut *tx)
            .await?
            .rows_affected();
        sqlx::query("UPDATE samples SET analysis_state='pending' WHERE id=$1 AND analysis_state='failed'").bind(id).execute(&mut *tx).await?;
    }
    audit(&mut tx, &actor.sub, "job.reanalyze", "library", json!({}), json!({"samples": input.sample_ids.len(), "jobs": requeued}), &input.reason).await?;
    tx.commit().await?;
    s.sources.wake.notify_one();
    Ok(Json(json!({"ok": true, "jobs": requeued})))
}

// ------------------------------------------------------------ storage

#[derive(Deserialize)]
pub struct UploadLibraryQuery {
    offset: Option<i64>,
}

pub async fn uploaded_audio(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
    Query(query): Query<UploadLibraryQuery>,
) -> ApiResult<Json<Value>> {
    let offset = query.offset.unwrap_or(0).clamp(0, 100_000);
    let rows = sqlx::query(
        "SELECT u.id,u.kind,u.expected_bytes,u.status,u.created_at,s.filename,p.title AS pack_title
         FROM uploads u JOIN samples s ON s.id=u.sample_id LEFT JOIN packs p ON p.id=s.pack_id
         ORDER BY u.created_at DESC,u.id LIMIT 51 OFFSET $1",
    ).bind(offset).fetch_all(&s.db).await?;
    let uploads = rows.iter().take(50).map(|row| json!({
        "id": row.get::<String, _>("id"),
        "kind": row.get::<String, _>("kind"),
        "filename": row.get::<String, _>("filename"),
        "packTitle": row.get::<Option<String>, _>("pack_title"),
        "bytes": row.get::<i64, _>("expected_bytes"),
        "status": row.get::<String, _>("status"),
        "createdAt": row.get::<i64, _>("created_at"),
    })).collect::<Vec<_>>();
    Ok(Json(json!({ "uploads": uploads, "nextOffset": (rows.len() > 50).then_some(offset + 50) })))
}

/// `GET /v1/admin/storage`: what each store holds, from the database.
/// R2 exposes no capacity API: the quota is the one configured in Settings.
pub async fn storage(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    let c = &s.config;
    let originals = scalar(&s, "SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM samples WHERE object_key<>''").await?;
    let originals_n = scalar(&s, "SELECT count(*) FROM samples WHERE object_key<>''").await?;
    let catalog_bytes = scalar(&s, "SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM samples").await?;
    let catalog_n = scalar(&s, "SELECT count(*) FROM samples").await?;
    let previews_n = scalar(&s, "SELECT count(*) FROM media_previews").await?;
    let derivatives_n = scalar(&s, "SELECT count(*) FROM media_derivatives WHERE state='ready'").await?;
    let cache_bytes = scalar(&s, "SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM pilot_audio_cache WHERE ready=1").await?;
    let cache_n = scalar(&s, "SELECT count(*) FROM pilot_audio_cache WHERE ready=1").await?;
    let quota = setting(&s, "storage").await["quotaBytes"].as_i64().unwrap_or(0);
    let host = s.host.sample(&c.cloud_data_dir);
    Ok(Json(json!({
        "providers": [
            {"id": "drive", "name": "Google Drive sources", "role": "Original files (source of truth)", "configured": !c.google_client_id.is_empty() || crate::connections::client(c).is_ok(), "objects": catalog_n, "bytes": catalog_bytes},
            {"id": "r2-originals", "name": "Cloudflare R2 originals", "role": "Uploaded originals", "configured": c.storage_ready(), "bucket": c.r2_bucket, "objects": originals_n, "bytes": originals},
            {"id": "r2-previews", "name": "Cloudflare R2 previews + CDN", "role": "Instant previews (public CDN)", "configured": c.previews_ready(), "bucket": c.preview_r2_bucket, "cdn": c.preview_public_url, "objects": previews_n + derivatives_n, "bytes": Value::Null},
            {"id": "r2-cache", "name": "Cloudflare R2 listen cache", "role": "Private full-listen cache", "configured": !c.r2_cache_access_key.is_empty(), "bucket": c.r2_cache_bucket, "objects": cache_n, "bytes": cache_bytes},
        ],
        "quotaBytes": if quota > 0 { json!(quota) } else { Value::Null },
        "usedBytes": catalog_bytes + cache_bytes,
        "localDisk": host.as_ref().map(|h| h["disk"].clone()),
        // The preview CDN refuses requests from the origin's own IP, so it cannot be probed from here.
        "cdnHealth": {"status": "unknown", "note": "The CDN cannot be probed from the origin server"},
        "orphanDetection": {"available": false, "note": "Listing R2 buckets is not enabled; missing references are reported under Library health"},
        "signedUrlTtlSeconds": {"preview": 120, "download": 300, "upload": 900, "playbackGrant": 120},
    })))
}

// ------------------------------------------------------------ analytics

fn day_series(rows: &[sqlx::any::AnyRow]) -> ApiResult<HashMap<i64, i64>> {
    rows.iter().map(|r| Ok((r.try_get::<i64, _>("d")?, r.try_get::<i64, _>("n")?))).collect()
}

async fn analytics_data(s: &AppState, from: i64, to: i64) -> ApiResult<Value> {
    let by_day = |sql: &'static str| {
        let s = s.clone();
        async move { day_series(&sqlx::query(sql).bind(from).bind(to).fetch_all(&s.db).await?) }
    };
    let (dau, streams, downloads, logins, signups) = tokio::try_join!(
        by_day("SELECT created_at/86400000 AS d,count(DISTINCT user_id) AS n FROM usage_events WHERE created_at>=$1 AND created_at<$2 GROUP BY created_at/86400000"),
        by_day("SELECT created_at/86400000 AS d,count(*) AS n FROM usage_events WHERE kind='stream' AND created_at>=$1 AND created_at<$2 GROUP BY created_at/86400000"),
        by_day("SELECT created_at/86400000 AS d,count(*) AS n FROM usage_events WHERE kind='download' AND created_at>=$1 AND created_at<$2 GROUP BY created_at/86400000"),
        by_day("SELECT created_at/86400000 AS d,count(*) AS n FROM usage_events WHERE kind='login' AND created_at>=$1 AND created_at<$2 GROUP BY created_at/86400000"),
        by_day("SELECT created_at/86400000 AS d,count(*) AS n FROM users WHERE created_at>=$1 AND created_at<$2 GROUP BY created_at/86400000"),
    )?;
    let mut series = Vec::new();
    for day in from / DAY_MS..=(to - 1) / DAY_MS {
        series.push(json!({
            "date": day * DAY_MS,
            "activeUsers": dau.get(&day).copied().unwrap_or(0),
            "streams": streams.get(&day).copied().unwrap_or(0),
            "downloads": downloads.get(&day).copied().unwrap_or(0),
            "logins": logins.get(&day).copied().unwrap_or(0),
            "newUsers": signups.get(&day).copied().unwrap_or(0),
        }));
    }
    let mau: i64 = sqlx::query_scalar::<_, Option<i64>>("SELECT count(DISTINCT user_id) FROM usage_events WHERE created_at>=$1 AND created_at<$2")
        .bind(to - 30 * DAY_MS).bind(to).fetch_one(&s.db).await?.unwrap_or(0);
    let top = |sql: &'static str| {
        let s = s.clone();
        async move {
            sqlx::query(sql).bind(from).bind(to).fetch_all(&s.db).await?.iter().map(|r| -> ApiResult<Value> {
                Ok(json!({"id": r.try_get::<String, _>("id")?, "name": r.try_get::<Option<String>, _>("name")?, "streams": r.try_get::<i64, _>("streams")?, "downloads": r.try_get::<i64, _>("downloads")?}))
            }).collect::<ApiResult<Vec<_>>>()
        }
    };
    let (samples, packs) = tokio::try_join!(
        top("SELECT e.sample_id AS id,MIN(s.name) AS name,CAST(SUM(CASE WHEN e.kind='stream' THEN 1 ELSE 0 END) AS BIGINT) AS streams,CAST(SUM(CASE WHEN e.kind='download' THEN 1 ELSE 0 END) AS BIGINT) AS downloads FROM usage_events e LEFT JOIN samples s ON s.id=e.sample_id WHERE e.sample_id<>'' AND e.created_at>=$1 AND e.created_at<$2 GROUP BY e.sample_id ORDER BY count(*) DESC LIMIT 10"),
        top("SELECT e.pack_id AS id,MIN(p.title) AS name,CAST(SUM(CASE WHEN e.kind='stream' THEN 1 ELSE 0 END) AS BIGINT) AS streams,CAST(SUM(CASE WHEN e.kind='download' THEN 1 ELSE 0 END) AS BIGINT) AS downloads FROM usage_events e LEFT JOIN packs p ON p.id=e.pack_id WHERE e.pack_id<>'' AND e.created_at>=$1 AND e.created_at<$2 GROUP BY e.pack_id ORDER BY count(*) DESC LIMIT 10"),
    )?;
    let split = |sql: &'static str| {
        let s = s.clone();
        async move {
            sqlx::query(sql).bind(from).bind(to).fetch_all(&s.db).await?.iter().map(|r| -> ApiResult<Value> {
                Ok(json!({"key": r.try_get::<String, _>("k")?, "users": r.try_get::<i64, _>("n")?}))
            }).collect::<ApiResult<Vec<_>>>()
        }
    };
    let (platforms, countries) = tokio::try_join!(
        split("SELECT platform AS k,count(DISTINCT user_id) AS n FROM usage_events WHERE platform<>'' AND created_at>=$1 AND created_at<$2 GROUP BY platform ORDER BY n DESC"),
        split("SELECT country AS k,count(DISTINCT user_id) AS n FROM usage_events WHERE country<>'' AND created_at>=$1 AND created_at<$2 GROUP BY country ORDER BY n DESC LIMIT 20"),
    )?;
    let data_since: Option<i64> = sqlx::query_scalar("SELECT MIN(created_at) FROM usage_events").fetch_one(&s.db).await?;
    Ok(json!({
        "range": {"from": from, "to": to},
        "series": series,
        "monthlyActiveUsers": mau,
        "topSamples": samples,
        "topPacks": packs,
        "platforms": platforms,
        "countries": countries,
        "dataSince": data_since,
    }))
}

/// `GET /v1/admin/analytics?from&to`: daily series and breakdowns (aggregated in SQL).
pub async fn analytics(State(s): State<AppState>, _: Staff<perm::AnalyticsRead>, Query(range): Query<Range>) -> ApiResult<Json<Value>> {
    let (from, to) = range.resolve()?;
    Ok(Json(analytics_data(&s, from, to).await?))
}

/// `GET /v1/admin/analytics/export.csv?from&to`: the daily series as CSV.
pub async fn analytics_export(State(s): State<AppState>, _: Staff<perm::AnalyticsRead>, Query(range): Query<Range>) -> ApiResult<Response> {
    let (from, to) = range.resolve()?;
    let data = analytics_data(&s, from, to).await?;
    let mut out = String::from("date,active_users,streams,downloads,logins,new_users\n");
    for row in data["series"].as_array().into_iter().flatten() {
        let date = chrono::DateTime::from_timestamp_millis(row["date"].as_i64().unwrap_or(0)).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
        out.push_str(&format!("{date},{},{},{},{},{}\n", row["activeUsers"], row["streams"], row["downloads"], row["logins"], row["newUsers"]));
    }
    Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"r9cloud-analytics.csv\""), (header::CACHE_CONTROL, "no-store")], out).into_response())
}

// ------------------------------------------------------------ settings

/// Defaults for every editable settings group. Secrets and environment values are not here.
fn defaults(key: &str) -> Option<Value> {
    Some(match key {
        "general" => json!({"siteName": "R9-CLOUD", "supportEmail": ""}),
        "branding" => json!({"productName": "R9-CLOUD", "accent": "#635BFF"}),
        "maintenance" => json!({"enabled": false, "message": ""}),
        "storage" => json!({"quotaBytes": 0}),
        "notifications" => json!({"failedJobs": true, "serviceDown": true, "backupFailures": true, "storageWarningPercent": 85, "discord": false}),
        "flags" => json!({"plugins": false, "backups": true, "analytics": true, "releases": true, "billing": false}),
        "updates" => json!({"defaultChannel": "stable", "minimumVersion": ""}),
        "packs.featured" => json!({"ids": []}),
        // Which jobs the AI may do, and how many AI calls a day at most. The model
        // is chosen from the router's live list in its own endpoint.
        "ai" => json!({"model": "", "genre": true, "covers": true, "sounds": true, "descriptions": true, "artists": true, "search": true, "chat": true, "collections": true, "digest": true, "dailyLimit": 500,
            // Who does each of the assistant's jobs: a 9router model or provider, "" to let the
            // server choose from what 9router offers (`crate::ai_web`), "none" to leave the job out.
            "answerModel": "", "plannerModel": "", "verifierModel": "", "searchModel": "", "fetchModel": "", "imageModel": "", "webSearch": true, "images": true}),
        _ => return None,
    })
}
const SETTING_KEYS: &[&str] = &["general", "branding", "maintenance", "storage", "notifications", "flags", "updates", "packs.featured", "ai"];

fn validate(key: &str, value: &Value) -> ApiResult<()> {
    let obj = value.as_object().ok_or_else(|| ApiError::bad("Settings must be an object"))?;
    let defaults = defaults(key).ok_or_else(ApiError::not_found)?;
    for (k, v) in obj {
        let expected = defaults.get(k).ok_or_else(|| ApiError::bad(format!("Unknown setting {k}")))?;
        let same_type = matches!((expected, v), (Value::Bool(_), Value::Bool(_)) | (Value::String(_), Value::String(_)) | (Value::Number(_), Value::Number(_)) | (Value::Array(_), Value::Array(_)));
        if !same_type {
            return Err(ApiError::bad(format!("{k} has the wrong type")));
        }
        if let Value::String(text) = v {
            if text.chars().count() > 280 || text.chars().any(|ch| ch.is_control() && !(k == "message" && ch == '\n')) {
                return Err(ApiError::bad(format!("{k} is too long")));
            }
        }
    }
    let bad = |m: &str| Err(ApiError::bad(m.to_owned()));
    match key {
        "branding" => {
            if let Some(accent) = obj.get("accent").and_then(Value::as_str) {
                if !(accent.len() == 7 && accent.starts_with('#') && accent[1..].bytes().all(|b| b.is_ascii_hexdigit())) {
                    return bad("Accent must be a #RRGGBB colour");
                }
            }
        }
        "storage" => {
            if obj.get("quotaBytes").and_then(Value::as_i64).is_some_and(|q| q < 0) {
                return bad("Quota cannot be negative");
            }
        }
        "notifications" => {
            if obj.get("storageWarningPercent").and_then(Value::as_i64).is_some_and(|p| !(50..=99).contains(&p)) {
                return bad("Storage warning must be 50–99%");
            }
        }
        "updates" => {
            if obj.get("defaultChannel").and_then(Value::as_str).is_some_and(|c| c != "stable" && c != "beta") {
                return bad("Channel must be stable or beta");
            }
            if obj.get("minimumVersion").and_then(Value::as_str).is_some_and(|v| !v.is_empty() && crate::app_updates::version_of(v).is_none()) {
                return bad("Minimum version must look like 0.2.0");
            }
        }
        "flags" => {
            // A flag can only switch on a module whose backend exists in this server.
            if obj.get("billing").and_then(Value::as_bool) == Some(true) {
                return bad("Billing is controlled by ENABLE_BILLING on the server");
            }
        }
        "ai" => {
            if obj.contains_key("model") {
                return bad("Choose the model in the AI section");
            }
            if obj.get("dailyLimit").and_then(Value::as_i64).is_some_and(|n| !(0..=20_000).contains(&n)) {
                return bad("Daily AI limit must be 0–20000");
            }
            // A 9router model or provider id, "none", or empty to let the server choose.
            for job in ["answerModel", "plannerModel", "verifierModel", "searchModel", "fetchModel", "imageModel"] {
                if let Some(v) = obj.get(job) {
                    let ok = v.as_str().is_some_and(|m| m.len() <= 200 && m.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@~+[]".contains(c)));
                    if !ok {
                        return bad("A model is a 9router model or provider id, or empty");
                    }
                }
            }
        }
        "packs.featured" => {
            let ids = obj.get("ids").and_then(Value::as_array).cloned().unwrap_or_default();
            if ids.len() > 24 || ids.iter().any(|v| v.as_str().is_none_or(|id| !uuid_ok(id) && !r9_cloud_library::cloud::valid_sha(id))) {
                return bad("Feature up to 24 packs");
            }
        }
        _ => {}
    }
    Ok(())
}

/// Stored value merged over defaults.
pub async fn setting(s: &AppState, key: &str) -> Value {
    let mut value = defaults(key).unwrap_or(Value::Null);
    if let Ok(Some(raw)) = sqlx::query_scalar::<_, String>("SELECT value FROM app_settings WHERE key=$1").bind(key).fetch_optional(&s.db).await {
        if let (Some(base), Ok(Value::Object(stored))) = (value.as_object_mut(), serde_json::from_str::<Value>(&raw)) {
            for (k, v) in stored {
                if base.contains_key(&k) {
                    base.insert(k, v);
                }
            }
        }
    }
    value
}

/// Desktop startup data deliberately includes only public settings and
/// announcements explicitly addressed to the app.
pub async fn desktop_status(State(s): State<AppState>) -> ApiResult<impl IntoResponse> {
    let rows = sqlx::query(
        "SELECT id,kind,severity,title,body,created_at FROM admin_notifications
         WHERE resource_type='desktop_announcement' ORDER BY created_at DESC,id LIMIT 30",
    ).fetch_all(&s.db).await?;
    let announcements = rows.iter().map(|row| json!({
        "id": row.get::<String, _>("id"),
        "kind": row.get::<String, _>("kind"),
        "severity": row.get::<String, _>("severity"),
        "title": row.get::<String, _>("title"),
        "body": row.get::<String, _>("body"),
        "createdAt": row.get::<i64, _>("created_at"),
    })).collect::<Vec<_>>();
    let general = setting(&s, "general").await;
    let ai = setting(&s, "ai").await;
    let chat = crate::ai_chat::available(&s).await;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({
        "maintenance": setting(&s, "maintenance").await,
        "supportEmail": general["supportEmail"],
        "productName": setting(&s, "branding").await["productName"],
        "featuredPackIds": setting(&s, "packs.featured").await["ids"],
        "aiSearch": crate::ai_jobs::search_available(&s).await,
        "aiChat": chat,
        // What the assistant may use beyond the library: the web and pictures.
        "aiWeb": chat && ai["webSearch"] != false,
        "aiImages": chat && crate::ai_web::pictures_ready(&s, &ai).await,
        // The app shows a notice while R9 CLOUD is in maintenance or a core service is down.
        "serviceStatus": if setting(&s, "maintenance").await["enabled"].as_bool() == Some(true) { "maintenance" } else { crate::server_ops::service_status() },
        "announcements": announcements,
        "updates": crate::app_updates::status(&s).await,
        "flags": setting(&s, "flags").await,
    }))))
}

pub(crate) async fn require_cloud_available(s: &AppState) -> ApiResult<()> {
    if crate::monitor::maintenance(s).await {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "MAINTENANCE",
            "Cloud services are temporarily under maintenance".into(),
        ));
    }
    Ok(())
}

pub(crate) async fn admin_modules_enabled(
    State(s): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let module = request.uri().path().strip_prefix("/v1/admin/")
        .and_then(|path| path.split('/').next());
    if let Some(module @ ("backups" | "analytics" | "releases")) = module {
        if setting(&s, "flags").await[module] == false {
            return ApiError(StatusCode::NOT_FOUND, "MODULE_DISABLED", "This module is disabled in Admin Settings".into()).into_response();
        }
    }
    next.run(request).await
}

/// `GET /v1/admin/settings`: every group plus read-only server facts.
pub async fn settings(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    let mut groups = serde_json::Map::new();
    for key in SETTING_KEYS {
        groups.insert((*key).into(), setting(&s, key).await);
    }
    let discord = discord_webhook(&s).await.map(|(_, source)| source);
    let c = &s.config;
    Ok(Json(json!({
        "settings": groups,
        "server": {
            "authentication": {"provider": if c.vps_auth.is_some() {"google"} else if c.supabase_url.is_empty() {"none"} else {"supabase"}, "adminWebSignIn": !c.admin_web_callback_url.is_empty(), "publicSignUp": !c.owner_only, "accessTokenSeconds": 300, "adminSessionHours": 12},
            "streaming": {"fullStream": c.full_stream_enabled, "previews": c.previews_ready(), "mediaUrl": c.media_public_url},
            "realtime": {"transport": "sse", "replayDays": admin_events::RETENTION_MS / DAY_MS, "heartbeatSeconds": 15},
            "billing": {"enabled": c.billing_enabled, "mode": "test"},
            "storage": {"originals": c.storage_ready(), "previews": c.previews_ready()},
            "discord": {"configured": discord.is_some(), "source": discord},
        },
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingInput {
    value: Value,
    reason: String,
}

/// `PUT /v1/admin/settings/{key}`: replace one group (validated, audited).
pub async fn set_setting(
    State(s): State<AppState>,
    Staff(actor, role, ..): Staff<perm::Read>,
    Path(key): Path<String>,
    Json(input): Json<SettingInput>,
) -> ApiResult<Json<Value>> {
    // Featured packs are a catalog decision; everything else is a setting.
    let needed = if key == "packs.featured" { Perm::CatalogWrite } else { Perm::SettingsWrite };
    crate::rbac::check(&actor, role, needed)?;
    reason(&input.reason)?;
    validate(&key, &input.value)?;
    let before = setting(&s, &key).await;
    let mut merged = before.clone();
    if let (Some(base), Some(update)) = (merged.as_object_mut(), input.value.as_object()) {
        for (k, v) in update {
            base.insert(k.clone(), v.clone());
        }
    }
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO app_settings(key,value,updated_by,updated_at) VALUES($1,$2,$3,$4) ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at")
        .bind(&key).bind(merged.to_string()).bind(&actor.sub).bind(now()).execute(&mut *tx).await?;
    let action = if key == "packs.featured" { "packs.featured".to_owned() } else { format!("settings.{key}") };
    audit(&mut tx, &actor.sub, &action, &key, before, merged.clone(), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"key": key, "value": merged})))
}

// ------------------------------------------------------------ notifications

/// Only an official Discord webhook endpoint is ever called.
fn valid_discord_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else { return false };
    url.scheme() == "https"
        && matches!(url.host_str(), Some("discord.com" | "discordapp.com" | "ptb.discord.com" | "canary.discord.com"))
        && url.path().starts_with("/api/webhooks/")
        && url.path().split('/').filter(|p| !p.is_empty()).count() >= 4
}

fn discord_path(s: &AppState) -> std::path::PathBuf {
    s.config.cloud_data_dir.join("discord-webhook.sealed")
}

/// Where the webhook comes from: saved (sealed) from Admin Web, else the server env.
pub(crate) async fn discord_webhook(s: &AppState) -> Option<(String, &'static str)> {
    if let Ok(sealed) = tokio::fs::read_to_string(discord_path(s)).await {
        if let Ok(value) = crate::connections::unseal(&s.config, &sealed) {
            if valid_discord_url(&value) {
                return Some((value, "admin"));
            }
        }
    }
    let value = std::env::var("ADMIN_DISCORD_WEBHOOK_URL").ok()?;
    valid_discord_url(&value).then_some((value, "env"))
}

pub(crate) async fn send_discord(s: &AppState, url: String, content: String) -> Result<(), ApiError> {
    let response = s
        .http
        .post(url)
        .timeout(Duration::from_secs(8))
        .json(&json!({"content": content.chars().take(1900).collect::<String>(), "allowed_mentions": {"parse": []}}))
        .send()
        .await
        .map_err(|_| ApiError(StatusCode::BAD_GATEWAY, "DISCORD_UNREACHABLE", "Could not reach Discord".into()))?;
    if !response.status().is_success() {
        return Err(ApiError(StatusCode::BAD_GATEWAY, "DISCORD_REJECTED", format!("Discord refused the message ({})", response.status().as_u16())));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscordInput {
    /// Empty removes the saved webhook (the env one, if any, applies again).
    url: String,
}

/// `PUT /v1/admin/notifications/discord`: save or remove the webhook. It is
/// checked with a real message, sealed on the server and never sent back.
pub async fn set_discord(State(s): State<AppState>, Staff(actor, ..): Staff<perm::SettingsWrite>, Json(input): Json<DiscordInput>) -> ApiResult<Json<Value>> {
    let value = input.url.trim();
    let path = discord_path(&s);
    if value.is_empty() {
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(anyhow::Error::from(e).into()),
        }
    } else {
        if !valid_discord_url(value) {
            return Err(ApiError::bad("Paste a Discord webhook URL (https://discord.com/api/webhooks/...)"));
        }
        send_discord(&s, value.to_owned(), "R9 CLOUD Admin: Discord notifications are connected.".into()).await?;
        crate::cover_search::write_sealed(&s, &path, value).await?;
    }
    let source = discord_webhook(&s).await.map(|(_, source)| source);
    crate::admin::audit_now(&s, &actor.sub, "notifications.discord", "discord", json!({"configured": !value.is_empty()}), "Discord webhook changed").await?;
    Ok(Json(json!({"configured": source.is_some(), "source": source})))
}

/// `POST /v1/admin/notifications/discord/test`: send one test message.
pub async fn test_discord(State(s): State<AppState>, _: Staff<perm::SettingsWrite>) -> ApiResult<Json<Value>> {
    let (url, _) = discord_webhook(&s).await.ok_or_else(|| ApiError::conflict("No Discord webhook is set"))?;
    send_discord(&s, url, "R9 CLOUD Admin: test notification.".into()).await?;
    Ok(Json(json!({"sent": true})))
}

/// Raise a notification once per `dedupe_key` per 30 minutes. Returns whether it was new.
pub async fn raise(s: &AppState, kind: &str, severity: &str, title: &str, body: &str, resource: (&str, &str), perm: Perm, dedupe_key: &str) -> ApiResult<bool> {
    let mut tx = s.db.begin().await?;
    if !dedupe_key.is_empty() {
        let recent: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_notifications WHERE dedupe_key=$1 AND created_at>=$2")
            .bind(dedupe_key).bind(now() - 30 * 60 * 1000).fetch_one(&mut *tx).await?;
        if recent > 0 {
            return Ok(false);
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query("INSERT INTO admin_notifications(id,kind,severity,title,body,resource_type,resource_id,perm,dedupe_key,created_by,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,'system',$10)")
        .bind(&id).bind(kind).bind(severity).bind(title).bind(body).bind(resource.0).bind(resource.1).bind(perm.as_str()).bind(dedupe_key).bind(now())
        .execute(&mut *tx).await?;
    admin_events::emit(&mut tx, "notification.created", "notification", &id, perm, json!({"kind": kind, "severity": severity, "title": title})).await?;
    tx.commit().await?;
    if setting(s, "notifications").await["discord"].as_bool() == Some(true) {
        if let Some((url, _)) = discord_webhook(s).await {
            let state = s.clone();
            let content = format!("**{}** [{}]\n{}", title, severity, body);
            tokio::spawn(async move {
                let _ = send_discord(&state, url, content).await;
            });
        }
    }
    Ok(true)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationQuery {
    unread: Option<bool>,
    before: Option<i64>,
    limit: Option<i64>,
}

/// `GET /v1/admin/notifications`: newest first, with read state for this staff member.
pub async fn notifications(State(s): State<AppState>, AnyStaff(claims, role): AnyStaff, Query(q): Query<NotificationQuery>) -> ApiResult<Json<Value>> {
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let before = q.before.unwrap_or(i64::MAX);
    let rows = sqlx::query("SELECT n.*,r.read_at FROM admin_notifications n LEFT JOIN admin_notification_reads r ON r.notification_id=n.id AND r.user_id=$1 WHERE n.created_at<$2 ORDER BY n.created_at DESC LIMIT 500")
        .bind(&claims.sub).bind(before).fetch_all(&s.db).await?;
    let mut items = Vec::new();
    let mut unread = 0;
    for r in rows {
        let perm = Perm::parse(&r.try_get::<String, _>("perm")?).unwrap_or(Perm::BackupsRestore);
        if !role.can(perm) {
            continue;
        }
        let read_at: Option<i64> = r.try_get("read_at")?;
        if read_at.is_none() {
            unread += 1;
        }
        if q.unread == Some(true) && read_at.is_some() {
            continue;
        }
        if (items.len() as i64) < limit {
            items.push(json!({
                "id": r.try_get::<String, _>("id")?, "kind": r.try_get::<String, _>("kind")?, "severity": r.try_get::<String, _>("severity")?,
                "title": r.try_get::<String, _>("title")?, "body": r.try_get::<String, _>("body")?,
                "resourceType": r.try_get::<String, _>("resource_type")?, "resourceId": r.try_get::<String, _>("resource_id")?,
                "createdAt": r.try_get::<i64, _>("created_at")?, "readAt": read_at,
            }));
        }
    }
    Ok(Json(json!({"notifications": items, "unread": unread})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkRead {
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    all: bool,
}

/// `POST /v1/admin/notifications/read`: mark some or all as read (per staff member).
pub async fn notifications_read(State(s): State<AppState>, AnyStaff(claims, _): AnyStaff, Json(input): Json<MarkRead>) -> ApiResult<Json<Value>> {
    if input.ids.len() > 500 || input.ids.iter().any(|id| !uuid_ok(id)) {
        return Err(ApiError::bad("Invalid notifications"));
    }
    let ids: Vec<String> = if input.all {
        sqlx::query_scalar("SELECT id FROM admin_notifications n WHERE NOT EXISTS(SELECT 1 FROM admin_notification_reads r WHERE r.notification_id=n.id AND r.user_id=$1) LIMIT 2000")
            .bind(&claims.sub).fetch_all(&s.db).await?
    } else {
        input.ids
    };
    let mut tx = s.db.begin().await?;
    for id in &ids {
        sqlx::query("INSERT INTO admin_notification_reads(user_id,notification_id,read_at) VALUES($1,$2,$3) ON CONFLICT(user_id,notification_id) DO NOTHING")
            .bind(&claims.sub).bind(id).bind(now()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(json!({"ok": true, "marked": ids.len()})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Announcement {
    kind: String,
    severity: String,
    title: String,
    body: String,
    #[serde(default)]
    desktop: bool,
}

/// `POST /v1/admin/notifications`: a staff announcement (maintenance, app update).
pub async fn announce(State(s): State<AppState>, Staff(actor, ..): Staff<perm::NotificationsManage>, Json(input): Json<Announcement>) -> ApiResult<Json<Value>> {
    if !["maintenance", "update", "announcement"].contains(&input.kind.as_str()) || !["info", "warning", "critical"].contains(&input.severity.as_str()) {
        return Err(ApiError::bad("Unknown announcement type"));
    }
    if input.title.trim().is_empty() || input.title.chars().count() > 120 || input.body.chars().count() > 2000 || input.title.chars().any(char::is_control) {
        return Err(ApiError::bad("Use a title up to 120 characters and a body up to 2000"));
    }
    let resource = if input.desktop { "desktop_announcement" } else { "announcement" };
    raise(&s, &input.kind, &input.severity, input.title.trim(), &input.body, (resource, &actor.sub), Perm::Read, "").await?;
    crate::admin::audit_now(&s, &actor.sub, "notification.announce", &input.kind, json!({"title": input.title, "desktop": input.desktop}), "Staff announcement").await?;
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------ backups

/// `GET /v1/admin/backups`: runs reported by the backup job, newest first.
pub async fn backups(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT * FROM backup_runs ORDER BY started_at DESC LIMIT 100").fetch_all(&s.db).await?;
    let runs = rows.iter().map(|r| -> ApiResult<Value> {
        Ok(json!({"id": r.try_get::<String, _>("id")?, "startedAt": r.try_get::<i64, _>("started_at")?, "finishedAt": r.try_get::<i64, _>("finished_at")?,
            "ok": r.try_get::<i64, _>("ok")? != 0, "sizeBytes": r.try_get::<i64, _>("size_bytes")?, "snapshotId": r.try_get::<String, _>("snapshot_id")?,
            "error": r.try_get::<String, _>("error")?, "host": r.try_get::<String, _>("host")?}))
    }).collect::<ApiResult<Vec<_>>>()?;
    let last_ok = runs.iter().find(|r| r["ok"] == true).cloned();
    let last = runs.first().cloned();
    // Daily timer: no success in 26 h is overdue; no data at all is unknown, never "healthy".
    let status = match (&last, &last_ok) {
        (None, _) => "unknown",
        (Some(last), _) if last["ok"] == false => "failed",
        (_, Some(ok)) if now() - ok["finishedAt"].as_i64().unwrap_or(0) > 26 * 3_600_000 => "overdue",
        _ => "ok",
    };
    Ok(Json(json!({"status": status, "lastRun": last, "lastSuccess": last_ok, "runs": runs})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestoreRequest {
    snapshot_id: String,
    reason: String,
}

/// `POST /v1/admin/backups/restore-request`: records an approved restore request.
/// The restore itself runs on the server from the runbook; the web never executes it.
pub async fn restore_request(State(s): State<AppState>, Staff(actor, ..): Staff<perm::BackupsRestore>, Json(input): Json<RestoreRequest>) -> ApiResult<Json<Value>> {
    reason(&input.reason)?;
    if !safe_token(&input.snapshot_id, 80) {
        return Err(ApiError::bad("Invalid snapshot"));
    }
    let known: i64 = sqlx::query_scalar("SELECT count(*) FROM backup_runs WHERE snapshot_id=$1 AND ok=1").bind(&input.snapshot_id).fetch_one(&s.db).await?;
    if known == 0 {
        return Err(ApiError::not_found());
    }
    crate::admin::audit_now(&s, &actor.sub, "backup.restore_requested", &input.snapshot_id, json!({}), &input.reason).await?;
    raise(&s, "backup", "critical", "Restore requested", &format!("Snapshot {} — follow docs/admin/ADMIN_DEPLOYMENT.md (Restore).", input.snapshot_id), ("backup", &input.snapshot_id), Perm::Read, "").await?;
    Ok(Json(json!({"ok": true, "runbook": "docs/admin/ADMIN_DEPLOYMENT.md#restore"})))
}

// ------------------------------------------------------------ releases (GitHub)

fn releases_repo() -> String {
    std::env::var("RELEASES_REPO").ok().filter(|r| r.split('/').count() == 2 && r.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))).unwrap_or_else(|| "DEVSKB666/R9-CLOUD".into())
}

fn github() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("r9cloud-admin")
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let ok = attempt.previous().len() < 4 && attempt.url().scheme() == "https" && attempt.url().host_str().is_some_and(|h| h == "github.com" || h.ends_with(".githubusercontent.com") || h == "api.github.com");
            if ok { attempt.follow() } else { attempt.stop() }
        }))
        .build()
        .expect("HTTP client")
}

static RELEASE_CACHE: std::sync::Mutex<Option<(std::time::Instant, Value)>> = std::sync::Mutex::new(None);

fn asset_platform(name: &str) -> (&'static str, &'static str) {
    let lower = name.to_ascii_lowercase();
    let os = if lower.ends_with(".dmg") || lower.contains(".app.tar") || lower.contains("darwin") || lower.contains("macos") { "macos" } else if lower.ends_with(".exe") || lower.ends_with(".msi") || lower.contains("windows") || lower.contains(".nsis") { "windows" } else if lower == "latest.json" { "manifest" } else { "other" };
    let arch = if lower.contains("universal") { "universal" } else if lower.contains("aarch64") || lower.contains("arm64") { "arm64" } else if lower.contains("x64") || lower.contains("x86_64") || lower.contains("amd64") { "x64" } else { "" };
    (os, arch)
}

fn is_app_release(tag: &str) -> bool {
    tag.strip_prefix('v').and_then(|rest| rest.chars().next()).is_some_and(|c| c.is_ascii_digit())
}

pub(crate) async fn fetch_releases(force: bool) -> ApiResult<Value> {
    if !force {
        if let Some((at, value)) = RELEASE_CACHE.lock().unwrap().as_ref() {
            if at.elapsed() < Duration::from_secs(300) {
                return Ok(value.clone());
            }
        }
    }
    let repo = releases_repo();
    let mut request = github().get(format!("https://api.github.com/repos/{repo}/releases?per_page=100")).header("accept", "application/vnd.github+json");
    if let Ok(token) = std::env::var("RELEASES_ADMIN_TOKEN") {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(|_| ApiError::config("GitHub releases"))?;
    if !response.status().is_success() {
        return Err(ApiError(StatusCode::BAD_GATEWAY, "UPSTREAM", format!("GitHub returned {}", response.status())));
    }
    let raw: Vec<Value> = response.json().await.map_err(|_| ApiError::config("GitHub releases"))?;
    // The releases repo also holds AI model downloads (stems-v1, chords-v1):
    // only app versions (v0.2.0, v0.1.1-beta.3) belong in the version list.
    let releases: Vec<Value> = raw.iter().filter(|r| is_app_release(r["tag_name"].as_str().unwrap_or_default())).map(|r| {
        let assets: Vec<Value> = r["assets"].as_array().into_iter().flatten().map(|a| {
            let name = a["name"].as_str().unwrap_or_default();
            let (os, arch) = asset_platform(name);
            json!({"name": name, "os": os, "arch": arch, "bytes": a["size"], "downloads": a["download_count"], "url": a["browser_download_url"], "signature": name.ends_with(".sig")})
        }).collect();
        json!({
            "id": r["id"], "tag": r["tag_name"], "name": r["name"], "channel": if r["prerelease"] == true {"beta"} else {"stable"},
            "draft": r["draft"], "publishedAt": r["published_at"], "createdAt": r["created_at"], "changelog": r["body"],
            "assets": assets, "url": r["html_url"],
        })
    }).collect();
    // The updater manifest the desktop actually reads.
    let manifest = match github().get(format!("https://github.com/{repo}/releases/latest/download/latest.json")).send().await {
        Ok(response) if response.status().is_success() => response.json::<Value>().await.ok().map(|m| {
            let platforms: Vec<Value> = m["platforms"].as_object().into_iter().flatten().map(|(k, v)| json!({"target": k, "signed": v["signature"].as_str().is_some_and(|s| !s.is_empty()), "url": v["url"]})).collect();
            json!({"version": m["version"], "pubDate": m["pub_date"], "notes": m["notes"], "platforms": platforms})
        }),
        _ => None,
    };
    let value = json!({"repo": repo, "releases": releases, "manifest": manifest, "canPublish": std::env::var("RELEASES_ADMIN_TOKEN").is_ok(), "fetchedAt": now()});
    *RELEASE_CACHE.lock().unwrap() = Some((std::time::Instant::now(), value.clone()));
    Ok(value)
}

#[derive(Deserialize)]
pub struct ReleaseQuery {
    refresh: Option<bool>,
}

/// `GET /v1/admin/releases`: releases and the live update manifest, from GitHub (cached 5 min).
pub async fn releases(State(s): State<AppState>, _: Staff<perm::Read>, Query(q): Query<ReleaseQuery>) -> ApiResult<Json<Value>> {
    let mut releases = fetch_releases(q.refresh == Some(true)).await?;
    let updates = setting(&s, "updates").await;
    releases["defaultChannel"] = updates["defaultChannel"].clone();
    releases["minimumVersion"] = updates["minimumVersion"].clone();
    releases["delivery"] = crate::app_updates::delivery(&releases);
    releases["installs"] = crate::app_updates::installs(&s).await?;
    Ok(Json(releases))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseChange {
    action: String,
    reason: String,
    /// The release notes, for `action: "notes"`.
    #[serde(default)]
    notes: Option<String>,
}

/// `POST /v1/admin/releases/{id}`: publish a draft, or move a release between
/// stable and beta. Signing is untouched: tauri-action signed the artifacts.
pub async fn release_action(State(s): State<AppState>, Staff(actor, ..): Staff<perm::ReleasesPublish>, Path(id): Path<u64>, Json(input): Json<ReleaseChange>) -> ApiResult<Json<Value>> {
    reason(&input.reason)?;
    let token = std::env::var("RELEASES_ADMIN_TOKEN").map_err(|_| ApiError::config("Release publishing (RELEASES_ADMIN_TOKEN)"))?;
    let patch = match input.action.as_str() {
        "publish" => json!({"draft": false}),
        "unpublish" => json!({"draft": true}),
        "beta" => json!({"prerelease": true}),
        "stable" => json!({"prerelease": false, "make_latest": "true"}),
        "notes" => {
            let notes = input.notes.as_deref().unwrap_or_default().trim();
            if notes.chars().count() > 20_000 {
                return Err(ApiError::bad("Release notes are too long"));
            }
            json!({"body": notes})
        }
        _ => return Err(ApiError::bad("Unknown release action")),
    };
    let response = github()
        .patch(format!("https://api.github.com/repos/{}/releases/{id}", releases_repo()))
        .bearer_auth(token)
        .header("accept", "application/vnd.github+json")
        .json(&patch)
        .send()
        .await
        .map_err(|_| ApiError::config("GitHub releases"))?;
    if !response.status().is_success() {
        return Err(ApiError(StatusCode::BAD_GATEWAY, "UPSTREAM", format!("GitHub returned {}", response.status())));
    }
    crate::admin::audit_now(&s, &actor.sub, &format!("release.{}", input.action), &id.to_string(), patch, &input.reason).await?;
    *RELEASE_CACHE.lock().unwrap() = None;
    crate::app_updates::forget();
    Ok(Json(json!({"ok": true})))
}

// ------------------------------------------------------------ plugins (catalog only)

async fn plugins_enabled(s: &AppState) -> bool {
    setting(s, "flags").await["plugins"].as_bool() == Some(true)
}

/// `GET /v1/admin/plugins`: catalog with versions. 404 while the flag is off.
pub async fn plugins(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    if !plugins_enabled(&s).await {
        return Err(ApiError::not_found());
    }
    let list = sqlx::query("SELECT * FROM plugins ORDER BY name").fetch_all(&s.db).await?;
    let versions = sqlx::query("SELECT * FROM plugin_versions ORDER BY created_at DESC").fetch_all(&s.db).await?;
    let mut by_plugin: HashMap<String, Vec<Value>> = HashMap::new();
    for v in &versions {
        by_plugin.entry(v.try_get("plugin_id")?).or_default().push(json!({
            "id": v.try_get::<String, _>("id")?, "version": v.try_get::<String, _>("version")?, "format": v.try_get::<String, _>("format")?,
            "os": v.try_get::<String, _>("os")?, "arch": v.try_get::<String, _>("arch")?, "bytes": v.try_get::<i64, _>("bytes")?,
            "sha256": v.try_get::<String, _>("sha256")?, "compatStatus": v.try_get::<String, _>("compat_status")?, "notes": v.try_get::<String, _>("notes")?,
            "stored": !v.try_get::<String, _>("object_key")?.is_empty(), "createdAt": v.try_get::<i64, _>("created_at")?,
        }));
    }
    let plugins = list.iter().map(|p| -> ApiResult<Value> {
        let id: String = p.try_get("id")?;
        Ok(json!({"id": id, "name": p.try_get::<String, _>("name")?, "vendor": p.try_get::<String, _>("vendor")?, "description": p.try_get::<String, _>("description")?,
            "status": p.try_get::<String, _>("status")?, "updatedAt": p.try_get::<i64, _>("updated_at")?, "versions": by_plugin.remove(&id).unwrap_or_default()}))
    }).collect::<ApiResult<Vec<_>>>()?;
    Ok(Json(json!({"plugins": plugins, "host": {"available": false, "note": "Plugin hosting is not part of this server"}})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginInput {
    name: String,
    #[serde(default)]
    vendor: String,
    #[serde(default)]
    description: String,
    status: String,
    reason: String,
}

fn short_text(value: &str, max: usize, required: bool) -> ApiResult<()> {
    if (required && value.trim().is_empty()) || value.chars().count() > max || value.chars().any(|c| c.is_control() && c != '\n') {
        return Err(ApiError::bad(format!("Use up to {max} characters")));
    }
    Ok(())
}

/// `PUT /v1/admin/plugins/{id}`: create or update a catalog entry.
pub async fn save_plugin(State(s): State<AppState>, Staff(actor, ..): Staff<perm::CatalogWrite>, Path(id): Path<String>, Json(input): Json<PluginInput>) -> ApiResult<Json<Value>> {
    if !plugins_enabled(&s).await {
        return Err(ApiError::not_found());
    }
    reason(&input.reason)?;
    if !uuid_ok(&id) || !["draft", "published", "archived"].contains(&input.status.as_str()) {
        return Err(ApiError::bad("Invalid plugin"));
    }
    short_text(&input.name, 120, true)?;
    short_text(&input.vendor, 120, false)?;
    short_text(&input.description, 2000, false)?;
    let mut tx = s.db.begin().await?;
    let at = now();
    sqlx::query("INSERT INTO plugins(id,name,vendor,description,status,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$6) ON CONFLICT(id) DO UPDATE SET name=excluded.name,vendor=excluded.vendor,description=excluded.description,status=excluded.status,updated_at=excluded.updated_at")
        .bind(&id).bind(input.name.trim()).bind(&input.vendor).bind(&input.description).bind(&input.status).bind(at).execute(&mut *tx).await?;
    audit(&mut tx, &actor.sub, "plugin.save", &id, json!({}), json!({"name": input.name, "status": input.status}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginVersionInput {
    version: String,
    format: String,
    os: String,
    arch: String,
    #[serde(default)]
    compat_status: Option<String>,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    bytes: i64,
    #[serde(default)]
    sha256: String,
    reason: String,
}

/// `POST /v1/admin/plugins/{id}/versions`: add a build; returns a presigned upload URL
/// when R2 is configured (the browser uploads straight to R2, never through the API).
pub async fn add_plugin_version(State(s): State<AppState>, Staff(actor, ..): Staff<perm::CatalogWrite>, Path(id): Path<String>, Json(input): Json<PluginVersionInput>) -> ApiResult<Json<Value>> {
    if !plugins_enabled(&s).await {
        return Err(ApiError::not_found());
    }
    reason(&input.reason)?;
    let version_ok = !input.version.is_empty() && input.version.len() <= 40 && input.version.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c));
    let compat = input.compat_status.as_deref().unwrap_or("untested");
    if !uuid_ok(&id)
        || !version_ok
        || !["vst2", "vst3", "au", "clap"].contains(&input.format.as_str())
        || !["windows", "macos"].contains(&input.os.as_str())
        || !["x64", "arm64", "universal"].contains(&input.arch.as_str())
        || !["untested", "compatible", "issues", "incompatible"].contains(&compat)
        || (input.format == "au" && input.os != "macos")
        || !(0..=4_000_000_000).contains(&input.bytes)
        || !(input.sha256.is_empty() || (input.sha256.len() == 64 && input.sha256.bytes().all(|b| b.is_ascii_hexdigit())))
    {
        return Err(ApiError::bad("Invalid plugin build"));
    }
    short_text(&input.notes, 2000, false)?;
    let exists: i64 = sqlx::query_scalar("SELECT count(*) FROM plugins WHERE id=$1").bind(&id).fetch_one(&s.db).await?;
    if exists == 0 {
        return Err(ApiError::not_found());
    }
    let version_id = uuid::Uuid::new_v4().to_string();
    let key = format!("plugins/{id}/{version_id}/{}-{}-{}-{}.zip", input.version, input.format, input.os, input.arch);
    let upload = if s.config.storage_ready() && input.bytes > 0 { Some(crate::storage::presign(&s.config, "PUT", &key, 900)?) } else { None };
    let mut tx = s.db.begin().await?;
    sqlx::query("INSERT INTO plugin_versions(id,plugin_id,version,format,os,arch,object_key,bytes,sha256,compat_status,notes,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(&version_id).bind(&id).bind(&input.version).bind(&input.format).bind(&input.os).bind(&input.arch)
        .bind(if upload.is_some() { key.as_str() } else { "" }).bind(input.bytes).bind(&input.sha256).bind(compat).bind(&input.notes).bind(now())
        .execute(&mut *tx).await.map_err(|e| match e { sqlx::Error::Database(ref d) if d.message().to_lowercase().contains("unique") => ApiError::conflict("This build already exists"), other => other.into() })?;
    audit(&mut tx, &actor.sub, "plugin.version", &id, json!({}), json!({"version": input.version, "format": input.format, "os": input.os, "arch": input.arch}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"id": version_id, "uploadUrl": upload})))
}

// ------------------------------------------------------------ billing (only when enabled)

/// `GET /v1/admin/subscriptions`: active subscriptions (billing must be enabled).
pub async fn subscriptions(State(s): State<AppState>, _: Staff<perm::BillingManage>) -> ApiResult<Json<Value>> {
    if !s.config.billing_enabled {
        return Err(ApiError::not_found());
    }
    let rows = sqlx::query("SELECT b.user_id,b.plan_id,b.status,b.credits_per_period,u.email,p.name FROM subscriptions b JOIN users u ON u.id=b.user_id LEFT JOIN plans p ON p.id=b.plan_id ORDER BY u.email LIMIT 1000").fetch_all(&s.db).await?;
    let list = rows.iter().map(|r| -> ApiResult<Value> {
        Ok(json!({"userId": r.try_get::<String, _>("user_id")?, "email": r.try_get::<String, _>("email")?, "planId": r.try_get::<String, _>("plan_id")?, "planName": r.try_get::<Option<String>, _>("name")?, "status": r.try_get::<String, _>("status")?, "creditsPerPeriod": r.try_get::<i64, _>("credits_per_period")?}))
    }).collect::<ApiResult<Vec<_>>>()?;
    Ok(Json(json!({"subscriptions": list})))
}

// ------------------------------------------------------------ rules run by the monitor

/// Notifications for failures the monitor detected. Called from the API monitor loop.
pub async fn rule_job_failed(s: &AppState, kind: &str, newly: i64, total: i64) {
    if setting(s, "notifications").await["failedJobs"].as_bool() != Some(true) {
        return;
    }
    let _ = raise(s, "job.failed", "warning", &format!("{newly} {kind} job(s) failed"), &format!("{total} {kind} jobs are now in the failed state."), ("job_kind", kind), Perm::Read, &format!("job.failed:{kind}")).await;
}

pub async fn rule_service(s: &AppState, service: &str, status: &str) {
    if status != "offline" || setting(s, "notifications").await["serviceDown"].as_bool() != Some(true) {
        return;
    }
    let _ = raise(s, "service.down", "critical", &format!("{service} is offline"), "No heartbeat for more than two minutes.", ("service", service), Perm::Read, &format!("service.down:{service}")).await;
}

pub async fn rule_storage(s: &AppState) {
    let quota = setting(s, "storage").await["quotaBytes"].as_i64().unwrap_or(0);
    let warn = setting(s, "notifications").await["storageWarningPercent"].as_i64().unwrap_or(85);
    if quota <= 0 {
        return;
    }
    let used = scalar(s, "SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM samples").await.unwrap_or(0) + scalar(s, "SELECT CAST(COALESCE(SUM(bytes),0) AS BIGINT) FROM pilot_audio_cache WHERE ready=1").await.unwrap_or(0);
    if used * 100 >= quota * warn {
        let _ = raise(s, "storage.capacity", "warning", "Storage is nearly full", &format!("{}% of the configured quota is used.", used * 100 / quota), ("storage", "quota"), Perm::Read, "storage.capacity").await;
    }
}

pub async fn rule_backups(s: &AppState, since: &mut i64) {
    let rows = sqlx::query("SELECT id,started_at,error FROM backup_runs WHERE ok=0 AND started_at>$1 ORDER BY started_at").bind(*since).fetch_all(&s.db).await;
    let Ok(rows) = rows else { return };
    for r in rows {
        let at: i64 = r.try_get("started_at").unwrap_or(0);
        *since = (*since).max(at);
        if setting(s, "notifications").await["backupFailures"].as_bool() == Some(true) {
            let error: String = r.try_get("error").unwrap_or_default();
            let id: String = r.try_get("id").unwrap_or_default();
            let _ = raise(s, "backup.failed", "critical", "Backup failed", &error.chars().take(500).collect::<String>(), ("backup", &id), Perm::Read, &format!("backup.failed:{id}")).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_app_versions_are_listed_as_releases() {
        assert!(is_app_release("v0.2.0"));
        assert!(is_app_release("v0.1.1-beta.7"));
        assert!(!is_app_release("stems-v1"));
        assert!(!is_app_release("chords-v1"));
        assert!(!is_app_release("v"));
    }
    #[test]
    fn platforms_and_release_assets_are_classified() {
        assert_eq!(platform_of("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit"), "macos");
        assert_eq!(platform_of("Mozilla/5.0 (Windows NT 10.0; Win64; x64)"), "windows");
        assert_eq!(platform_of(""), "");
        assert_eq!(asset_platform("R9-CLOUD_0.2.0_universal.dmg"), ("macos", "universal"));
        assert_eq!(asset_platform("R9-CLOUD_0.2.0_x64-setup.exe"), ("windows", "x64"));
        assert_eq!(asset_platform("latest.json"), ("manifest", ""));
    }
    #[test]
    fn settings_reject_unknown_keys_wrong_types_and_env_controlled_flags() {
        assert!(validate("maintenance", &json!({"enabled": true, "message": "Back soon"})).is_ok());
        assert!(validate("maintenance", &json!({"enabled": "yes"})).is_err());
        assert!(validate("maintenance", &json!({"databaseUrl": "x"})).is_err());
        assert!(validate("branding", &json!({"accent": "#12345G"})).is_err());
        assert!(validate("flags", &json!({"billing": true})).is_err());
        assert!(validate("notifications", &json!({"storageWarningPercent": 10})).is_err());
        assert!(validate("nope", &json!({})).is_err());
    }
}
