//! Admin Web surfaces that sit on top of the existing catalog API: the signed-in
//! staff member, staff roles, sessions, sign-in events, TOTP and a filterable,
//! exportable audit log. Every mutation writes an append-only audit row.
use crate::{
    auth::Claims,
    error::{ApiError, ApiResult},
    rbac::{self, perm, AnyStaff, Perm, Role, Staff},
    routes::now,
    vps_auth, AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{any::AnyRow, Row};
use subtle::ConstantTimeEq;

// ---------------------------------------------------------------- helpers

pub(crate) fn reason(value: &str) -> ApiResult<()> {
    let trimmed = value.trim();
    if trimmed.len() < 8 || value.chars().count() > 500 || value.chars().any(char::is_control) {
        return Err(ApiError::bad("Explain this change in at least eight characters"));
    }
    Ok(())
}

fn valid_user_id(value: &str) -> ApiResult<()> {
    uuid::Uuid::parse_str(value).map(|_| ()).map_err(|_| ApiError::bad("Invalid account ID"))
}

/// Append one audit row inside the caller's transaction (and, from Phase 2, the
/// matching realtime event). Secrets must never be passed in `before`/`after`.
pub(crate) async fn audit(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    actor: &str,
    action: &str,
    target: &str,
    before: Value,
    after: Value,
    reason: &str,
) -> ApiResult<()> {
    sqlx::query("INSERT INTO audit_log(id,actor_id,action,target_id,before_json,after_json,reason,created_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(actor)
        .bind(action)
        .bind(target)
        .bind(before.to_string())
        .bind(after.to_string())
        .bind(reason)
        .bind(now())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Audit an action that already happened outside a transaction (queue controls).
pub(crate) async fn audit_now(s: &AppState, actor: &str, action: &str, target: &str, after: Value, reason: &str) -> ApiResult<()> {
    let mut tx = s.db.begin().await?;
    audit(&mut tx, actor, action, target, json!({}), after, reason).await?;
    tx.commit().await?;
    Ok(())
}

/// Hide anything that looks like a credential before audit JSON leaves the server.
pub(crate) fn redact(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| {
                    let lower = k.to_ascii_lowercase();
                    let secret = ["secret", "token", "password", "apikey", "api_key", "credential", "private"]
                        .iter()
                        .any(|word| lower.contains(word));
                    (k, if secret { Value::String("[redacted]".into()) } else { redact(v) })
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(redact).collect()),
        other => other,
    }
}

/// Positional binds for dynamically built filters.
enum Bind {
    S(String),
    I(i64),
}
fn bind_all<'q>(
    mut query: sqlx::query::Query<'q, sqlx::Any, sqlx::any::AnyArguments<'q>>,
    binds: &'q [Bind],
) -> sqlx::query::Query<'q, sqlx::Any, sqlx::any::AnyArguments<'q>> {
    for bind in binds {
        query = match bind {
            Bind::S(v) => query.bind(v.as_str()),
            Bind::I(v) => query.bind(*v),
        };
    }
    query
}

/// Opaque `createdAt:id` cursor for newest-first lists.
fn parse_cursor(cursor: Option<&str>) -> ApiResult<Option<(i64, String)>> {
    let Some(cursor) = cursor.filter(|c| !c.is_empty()) else { return Ok(None) };
    let (at, id) = cursor.split_once(':').ok_or_else(|| ApiError::bad("Invalid cursor"))?;
    let at = at.parse::<i64>().map_err(|_| ApiError::bad("Invalid cursor"))?;
    if id.len() > 80 || id.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '-')) {
        return Err(ApiError::bad("Invalid cursor"));
    }
    Ok(Some((at, id.to_owned())))
}

fn limit(value: Option<i64>, default: i64, max: i64) -> i64 {
    value.unwrap_or(default).clamp(1, max)
}

/// Staff targets need SecurityManage; customers need UsersWrite. Nobody but the
/// Owner touches the Owner's sessions.
async fn may_manage_account(s: &AppState, actor: &Claims, actor_role: Role, target: &str) -> ApiResult<()> {
    if target == actor.sub {
        return Ok(());
    }
    match rbac::role_of(s, target).await? {
        Some(Role::Owner) => Err(ApiError::forbidden()),
        Some(_) => rbac::check(actor, actor_role, Perm::SecurityManage),
        None => rbac::check(actor, actor_role, Perm::UsersWrite),
    }
}

// ---------------------------------------------------------------- me

/// `GET /v1/admin/me`: who is signed in, their role, permissions and MFA state.
pub async fn me(State(s): State<AppState>, AnyStaff(claims, role): AnyStaff) -> ApiResult<Json<Value>> {
    let mfa = sqlx::query("SELECT enabled_at FROM admin_mfa WHERE user_id=$1")
        .bind(&claims.sub)
        .fetch_optional(&s.db)
        .await?;
    let enabled = match &mfa {
        Some(row) => row.try_get::<Option<i64>, _>("enabled_at")?.is_some(),
        None => false,
    };
    Ok(Json(json!({
        "userId": claims.sub,
        "email": claims.email,
        "role": role.as_str(),
        "permissions": role.perms().iter().map(|p| p.as_str()).collect::<Vec<_>>(),
        "mfa": {"enabled": enabled, "verified": claims.amr == "mfa"},
        "billingEnabled": s.config.billing_enabled,
        "features": crate::admin_modules::setting(&s, "flags").await,
        "siteName": crate::admin_modules::setting(&s, "general").await["siteName"],
        "branding": crate::admin_modules::setting(&s, "branding").await,
    })))
}

// ---------------------------------------------------------------- members

/// `GET /v1/admin/members`: the Owner plus every staff member.
pub async fn members(State(s): State<AppState>, _: Staff<perm::SecurityManage>) -> ApiResult<Json<Value>> {
    let mut list = Vec::new();
    if !s.config.owner_user_id.is_empty() {
        let email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id=$1")
            .bind(&s.config.owner_user_id)
            .fetch_optional(&s.db)
            .await?;
        list.push(json!({"userId": s.config.owner_user_id, "email": email.unwrap_or_default(), "role": "owner", "createdAt": Value::Null}));
    }
    let rows = sqlx::query("SELECT m.user_id,m.role,m.created_at,m.updated_at,u.email,u.status,(SELECT enabled_at FROM admin_mfa f WHERE f.user_id=m.user_id) AS mfa FROM admin_members m JOIN users u ON u.id=m.user_id ORDER BY m.created_at")
        .fetch_all(&s.db)
        .await?;
    for row in rows {
        list.push(json!({
            "userId": row.try_get::<String, _>("user_id")?,
            "email": row.try_get::<String, _>("email")?,
            "status": row.try_get::<String, _>("status")?,
            "role": row.try_get::<String, _>("role")?,
            "mfa": row.try_get::<Option<i64>, _>("mfa")?.is_some(),
            "createdAt": row.try_get::<i64, _>("created_at")?,
            "updatedAt": row.try_get::<i64, _>("updated_at")?,
        }));
    }
    Ok(Json(json!({"members": list})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemberInput {
    role: String,
    reason: String,
}

/// `PUT /v1/admin/members/{user}`: grant or change a staff role. Owner only.
pub async fn set_member(
    State(s): State<AppState>,
    Staff(actor, role, ..): Staff<perm::SecurityManage>,
    Path(user): Path<String>,
    Json(input): Json<MemberInput>,
) -> ApiResult<Json<Value>> {
    if role != Role::Owner {
        return Err(ApiError::forbidden());
    }
    valid_user_id(&user)?;
    reason(&input.reason)?;
    let new_role = Role::assignable(&input.role).ok_or_else(|| ApiError::bad("Unknown role"))?;
    if user == s.config.owner_user_id {
        return Err(ApiError::bad("The Owner's role cannot change"));
    }
    let mut tx = s.db.begin().await?;
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM users WHERE id=$1")
        .bind(&user)
        .fetch_optional(&mut *tx)
        .await?;
    if status.is_none() {
        return Err(ApiError::not_found());
    }
    let before: Option<String> = sqlx::query_scalar("SELECT role FROM admin_members WHERE user_id=$1")
        .bind(&user)
        .fetch_optional(&mut *tx)
        .await?;
    let at = now();
    sqlx::query("INSERT INTO admin_members(user_id,role,created_by,created_at,updated_at) VALUES($1,$2,$3,$4,$4) ON CONFLICT(user_id) DO UPDATE SET role=excluded.role,updated_at=excluded.updated_at")
        .bind(&user)
        .bind(new_role.as_str())
        .bind(&actor.sub)
        .bind(at)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, &actor.sub, "staff.role", &user, json!({"role": before}), json!({"role": new_role.as_str()}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true, "role": new_role.as_str()})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReasonInput {
    reason: String,
}
impl ReasonInput {
    pub(crate) fn reason(&self) -> &str {
        &self.reason
    }
}

/// `POST /v1/admin/members/{user}/remove`: revoke a staff role and end their Admin Web sessions.
pub async fn remove_member(
    State(s): State<AppState>,
    Staff(actor, role, ..): Staff<perm::SecurityManage>,
    Path(user): Path<String>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<Value>> {
    if role != Role::Owner {
        return Err(ApiError::forbidden());
    }
    valid_user_id(&user)?;
    reason(&input.reason)?;
    let mut tx = s.db.begin().await?;
    let before: Option<String> = sqlx::query_scalar("DELETE FROM admin_members WHERE user_id=$1 RETURNING role")
        .bind(&user)
        .fetch_optional(&mut *tx)
        .await?;
    let Some(before) = before else { return Err(ApiError::not_found()) };
    sqlx::query("DELETE FROM login_sessions WHERE user_id=$1 AND client_kind=$2")
        .bind(&user)
        .bind(vps_auth::ADMIN_CLIENT)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM admin_mfa WHERE user_id=$1").bind(&user).execute(&mut *tx).await?;
    audit(&mut tx, &actor.sub, "staff.remove", &user, json!({"role": before}), json!({"role": Value::Null}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

// ---------------------------------------------------------------- sessions

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionQuery {
    user: Option<String>,
    client: Option<String>,
    limit: Option<i64>,
}

fn session_json(row: &AnyRow) -> ApiResult<Value> {
    let token_hash: String = row.try_get("token_hash")?;
    Ok(json!({
        "id": &token_hash[..16],
        "userId": row.try_get::<String, _>("user_id")?,
        "email": row.try_get::<String, _>("email")?,
        "clientKind": row.try_get::<Option<String>, _>("client_kind")?.unwrap_or_else(|| "desktop".into()),
        "userAgent": row.try_get::<Option<String>, _>("user_agent")?.unwrap_or_default(),
        "ipHash": row.try_get::<Option<String>, _>("ip_hash")?.unwrap_or_default(),
        "createdAt": row.try_get::<Option<i64>, _>("created_at")?,
        "lastSeenAt": row.try_get::<Option<i64>, _>("last_seen_at")?,
        "expiresAt": row.try_get::<i64, _>("expires_at")?,
        "mfa": row.try_get::<Option<i64>, _>("mfa_at")?.is_some(),
    }))
}

/// `GET /v1/admin/sessions?user=&client=`: active refresh sessions.
/// Without `user`, lists everyone (UsersRead); staff may always list their own.
pub async fn sessions(
    State(s): State<AppState>,
    AnyStaff(claims, role): AnyStaff,
    Query(q): Query<SessionQuery>,
) -> ApiResult<Json<Value>> {
    let user = q.user.filter(|u| !u.is_empty());
    if user.as_deref() != Some(claims.sub.as_str()) {
        rbac::check(&claims, role, Perm::UsersRead)?;
    }
    let mut sql = String::from("SELECT l.token_hash,l.user_id,l.client_kind,l.user_agent,l.ip_hash,l.created_at,l.last_seen_at,l.expires_at,l.mfa_at,u.email FROM login_sessions l JOIN users u ON u.id=l.user_id WHERE l.expires_at>=$1");
    let mut binds = vec![Bind::I(chrono::Utc::now().timestamp())];
    if let Some(user) = &user {
        valid_user_id(user)?;
        binds.push(Bind::S(user.clone()));
        sql.push_str(&format!(" AND l.user_id=${}", binds.len()));
    }
    if let Some(client) = q.client.filter(|c| c == "desktop" || c == vps_auth::ADMIN_CLIENT) {
        binds.push(Bind::S(client));
        sql.push_str(&format!(" AND COALESCE(l.client_kind,'desktop')=${}", binds.len()));
    }
    sql.push_str(&format!(" ORDER BY COALESCE(l.last_seen_at,0) DESC LIMIT {}", limit(q.limit, 200, 500)));
    let rows = bind_all(sqlx::query(&sql), &binds).fetch_all(&s.db).await?;
    Ok(Json(json!({"sessions": rows.iter().map(session_json).collect::<ApiResult<Vec<_>>>()?})))
}

/// `POST /v1/admin/sessions/{id}/revoke`: end one session (the id is a hash prefix).
pub async fn revoke_session(
    State(s): State<AppState>,
    AnyStaff(claims, role): AnyStaff,
    Path(id): Path<String>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<Value>> {
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::bad("Invalid session"));
    }
    reason(&input.reason)?;
    let pattern = format!("{id}%");
    let owner: Option<String> = sqlx::query_scalar("SELECT user_id FROM login_sessions WHERE token_hash LIKE $1")
        .bind(&pattern)
        .fetch_optional(&s.db)
        .await?;
    let target = owner.ok_or_else(ApiError::not_found)?;
    may_manage_account(&s, &claims, role, &target).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM login_sessions WHERE token_hash LIKE $1 AND user_id=$2")
        .bind(&pattern)
        .bind(&target)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, &claims.sub, "session.revoke", &target, json!({"session": id}), json!({}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

/// `POST /v1/admin/users/{id}/logout-all`: end every session of one account.
/// Access tokens already issued stay valid until they expire (at most five minutes).
pub async fn logout_all(
    State(s): State<AppState>,
    AnyStaff(claims, role): AnyStaff,
    Path(user): Path<String>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<Value>> {
    valid_user_id(&user)?;
    reason(&input.reason)?;
    may_manage_account(&s, &claims, role, &user).await?;
    let mut tx = s.db.begin().await?;
    let removed = sqlx::query("DELETE FROM login_sessions WHERE user_id=$1")
        .bind(&user)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    audit(&mut tx, &claims.sub, "session.revoke_all", &user, json!({"sessions": removed}), json!({}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true, "revoked": removed})))
}

// ---------------------------------------------------------------- sign-in events

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventQuery {
    user: Option<String>,
    kind: Option<String>,
    ok: Option<bool>,
    cursor: Option<String>,
    limit: Option<i64>,
}

/// `GET /v1/admin/auth-events`: sign-in, sign-out and MFA attempts, newest first.
pub async fn auth_events(
    State(s): State<AppState>,
    _: Staff<perm::SecurityManage>,
    Query(q): Query<EventQuery>,
) -> ApiResult<Json<Value>> {
    let mut sql = String::from("SELECT e.id,e.user_id,e.kind,e.ok,e.client_kind,e.ip_hash,e.user_agent,e.detail,e.created_at,u.email FROM auth_events e LEFT JOIN users u ON u.id=e.user_id WHERE 1=1");
    let mut binds = Vec::new();
    if let Some(user) = q.user.filter(|u| !u.is_empty()) {
        valid_user_id(&user)?;
        binds.push(Bind::S(user));
        sql.push_str(&format!(" AND e.user_id=${}", binds.len()));
    }
    if let Some(kind) = q.kind.filter(|k| ["login", "logout", "mfa"].contains(&k.as_str())) {
        binds.push(Bind::S(kind));
        sql.push_str(&format!(" AND e.kind=${}", binds.len()));
    }
    if let Some(ok) = q.ok {
        binds.push(Bind::I(ok as i64));
        sql.push_str(&format!(" AND e.ok=${}", binds.len()));
    }
    if let Some((at, id)) = parse_cursor(q.cursor.as_deref())? {
        binds.push(Bind::I(at));
        let a = binds.len();
        binds.push(Bind::S(id));
        sql.push_str(&format!(" AND (e.created_at<${a} OR (e.created_at=${a} AND e.id<${}))", binds.len()));
    }
    let take = limit(q.limit, 100, 500);
    sql.push_str(&format!(" ORDER BY e.created_at DESC, e.id DESC LIMIT {}", take + 1));
    let rows = bind_all(sqlx::query(&sql), &binds).fetch_all(&s.db).await?;
    let mut events = Vec::new();
    let mut next = Value::Null;
    for (index, row) in rows.iter().enumerate() {
        let id: String = row.try_get("id")?;
        let at: i64 = row.try_get("created_at")?;
        if index as i64 == take {
            break;
        }
        if index as i64 == take - 1 && rows.len() as i64 > take {
            next = json!(format!("{at}:{id}"));
        }
        events.push(json!({
            "id": id,
            "userId": row.try_get::<Option<String>, _>("user_id")?.filter(|u| !u.is_empty()),
            "email": row.try_get::<Option<String>, _>("email")?,
            "kind": row.try_get::<String, _>("kind")?,
            "ok": row.try_get::<i64, _>("ok")? != 0,
            "clientKind": row.try_get::<String, _>("client_kind")?,
            "ipHash": row.try_get::<String, _>("ip_hash")?,
            "userAgent": row.try_get::<String, _>("user_agent")?,
            "detail": row.try_get::<String, _>("detail")?,
            "createdAt": at,
        }));
    }
    Ok(Json(json!({"events": events, "nextCursor": next})))
}

// ---------------------------------------------------------------- audit

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditQuery {
    actor: Option<String>,
    action: Option<String>,
    target: Option<String>,
    q: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
    cursor: Option<String>,
    limit: Option<i64>,
}

fn audit_filters(q: &AuditQuery) -> ApiResult<(String, Vec<Bind>)> {
    let mut sql = String::from(" FROM audit_log a LEFT JOIN users u ON u.id=a.actor_id WHERE 1=1");
    let mut binds = Vec::new();
    let text = |value: &Option<String>, max: usize| -> ApiResult<Option<String>> {
        match value.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            Some(v) if v.chars().count() <= max && !v.chars().any(char::is_control) => Ok(Some(v.to_owned())),
            Some(_) => Err(ApiError::bad("Filter is too long")),
            None => Ok(None),
        }
    };
    if let Some(actor) = text(&q.actor, 80)? {
        binds.push(Bind::S(actor));
        sql.push_str(&format!(" AND a.actor_id=${}", binds.len()));
    }
    if let Some(action) = text(&q.action, 80)? {
        binds.push(Bind::S(format!("{action}%")));
        sql.push_str(&format!(" AND a.action LIKE ${}", binds.len()));
    }
    if let Some(target) = text(&q.target, 200)? {
        binds.push(Bind::S(target));
        sql.push_str(&format!(" AND a.target_id=${}", binds.len()));
    }
    if let Some(search) = text(&q.q, 100)? {
        binds.push(Bind::S(format!("%{}%", search.to_lowercase())));
        let n = binds.len();
        sql.push_str(&format!(" AND (lower(a.reason) LIKE ${n} OR lower(a.action) LIKE ${n} OR lower(a.target_id) LIKE ${n} OR lower(COALESCE(u.email,'')) LIKE ${n})"));
    }
    if let Some(from) = q.from {
        binds.push(Bind::I(from));
        sql.push_str(&format!(" AND a.created_at>=${}", binds.len()));
    }
    if let Some(to) = q.to {
        binds.push(Bind::I(to));
        sql.push_str(&format!(" AND a.created_at<${}", binds.len()));
    }
    if let Some((at, id)) = parse_cursor(q.cursor.as_deref())? {
        binds.push(Bind::I(at));
        let a = binds.len();
        binds.push(Bind::S(id));
        sql.push_str(&format!(" AND (a.created_at<${a} OR (a.created_at=${a} AND a.id<${}))", binds.len()));
    }
    Ok((sql, binds))
}

fn audit_json(row: &AnyRow) -> ApiResult<Value> {
    let parse = |column: &str| -> ApiResult<Value> {
        let raw: String = row.try_get(column)?;
        Ok(redact(serde_json::from_str(&raw).unwrap_or(Value::Null)))
    };
    Ok(json!({
        "id": row.try_get::<String, _>("id")?,
        "actorId": row.try_get::<String, _>("actor_id")?,
        "actorEmail": row.try_get::<Option<String>, _>("email")?,
        "action": row.try_get::<String, _>("action")?,
        "targetId": row.try_get::<String, _>("target_id")?,
        "before": parse("before_json")?,
        "after": parse("after_json")?,
        "reason": row.try_get::<String, _>("reason")?,
        "createdAt": row.try_get::<i64, _>("created_at")?,
    }))
}

/// `GET /v1/admin/audit`: newest first. With no parameters the response is the
/// latest 500 rows, as the desktop console has always read it.
pub async fn audit_log(
    State(s): State<AppState>,
    _: Staff<perm::AuditRead>,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Json<Value>> {
    let (filters, binds) = audit_filters(&q)?;
    let take = limit(q.limit, 500, 500);
    let sql = format!("SELECT a.*,u.email{filters} ORDER BY a.created_at DESC, a.id DESC LIMIT {}", take + 1);
    let rows = bind_all(sqlx::query(&sql), &binds).fetch_all(&s.db).await?;
    let mut events = Vec::new();
    let mut next = Value::Null;
    for (index, row) in rows.iter().take(take as usize).enumerate() {
        let event = audit_json(row)?;
        if index as i64 == take - 1 && rows.len() as i64 > take {
            next = json!(format!("{}:{}", event["createdAt"], event["id"].as_str().unwrap_or_default()));
        }
        events.push(event);
    }
    Ok(Json(json!({"events": events, "nextCursor": next})))
}

fn csv_cell(value: &str) -> String {
    // Neutralise spreadsheet formulas and quote every cell.
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{value}") } else { value.to_owned() };
    format!("\"{}\"", value.replace('"', "\"\""))
}

/// `GET /v1/admin/audit/export.csv`: the same filters, up to 10 000 rows.
pub async fn audit_export(
    State(s): State<AppState>,
    Staff(claims, ..): Staff<perm::AuditExport>,
    Query(q): Query<AuditQuery>,
) -> ApiResult<Response> {
    let (filters, binds) = audit_filters(&q)?;
    let sql = format!("SELECT a.*,u.email{filters} ORDER BY a.created_at DESC, a.id DESC LIMIT 10000");
    let rows = bind_all(sqlx::query(&sql), &binds).fetch_all(&s.db).await?;
    let mut out = String::from("created_at,actor_id,actor_email,action,target_id,reason,before,after\n");
    for row in &rows {
        let event = audit_json(row)?;
        let at = chrono::DateTime::from_timestamp_millis(event["createdAt"].as_i64().unwrap_or(0))
            .map(|t| t.to_rfc3339())
            .unwrap_or_default();
        let cells = [
            at,
            event["actorId"].as_str().unwrap_or_default().to_owned(),
            event["actorEmail"].as_str().unwrap_or_default().to_owned(),
            event["action"].as_str().unwrap_or_default().to_owned(),
            event["targetId"].as_str().unwrap_or_default().to_owned(),
            event["reason"].as_str().unwrap_or_default().to_owned(),
            event["before"].to_string(),
            event["after"].to_string(),
        ];
        out.push_str(&cells.iter().map(|c| csv_cell(c)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    let mut tx = s.db.begin().await?;
    audit(&mut tx, &claims.sub, "audit.export", "audit_log", json!({}), json!({"rows": rows.len()}), "Audit log exported from Admin Web").await?;
    tx.commit().await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"r9cloud-audit.csv\""),
            (header::CACHE_CONTROL, "no-store"),
        ],
        out,
    )
        .into_response())
}

// ---------------------------------------------------------------- TOTP

const TOTP_STEP: i64 = 30;
const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub(crate) fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | byte as u32;
        bits += 8;
        while bits >= 5 {
            out.push(BASE32[((buffer >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(BASE32[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// RFC 6238 TOTP (HMAC-SHA1, 6 digits, 30 s), as every authenticator app implements it.
pub(crate) fn totp(secret: &[u8], step: i64) -> u32 {
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(&step.to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = (digest[19] & 0x0f) as usize;
    let value = u32::from_be_bytes([digest[offset] & 0x7f, digest[offset + 1], digest[offset + 2], digest[offset + 3]]);
    value % 1_000_000
}

/// The matching step within ±1 of `now`, newer than `last_step` (no replay).
pub(crate) fn verify_totp(secret: &[u8], code: &str, now_secs: i64, last_step: i64) -> Option<i64> {
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let current = now_secs / TOTP_STEP;
    let mut found = None;
    for step in [current - 1, current, current + 1] {
        let expected = format!("{:06}", totp(secret, step));
        if bool::from(expected.as_bytes().ct_eq(code.as_bytes())) && step > last_step {
            found = Some(step);
        }
    }
    found
}

fn recovery_hash(code: &str) -> String {
    hex::encode(Sha256::digest(code.trim().to_ascii_lowercase().replace('-', "").as_bytes()))
}

async fn mfa_failures(s: &AppState, user: &str) -> ApiResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM auth_events WHERE user_id=$1 AND kind='mfa' AND ok=0 AND created_at>=$2")
        .bind(user)
        .bind(now() - 10 * 60 * 1000)
        .fetch_one(&s.db)
        .await?)
}

/// `POST /v1/admin/mfa/setup`: a new secret for the authenticator app. Replaces
/// any unfinished enrolment; refused once MFA is enabled.
pub async fn mfa_setup(State(s): State<AppState>, AnyStaff(claims, _): AnyStaff) -> ApiResult<Json<Value>> {
    let enabled: Option<Option<i64>> = sqlx::query_scalar("SELECT enabled_at FROM admin_mfa WHERE user_id=$1")
        .bind(&claims.sub)
        .fetch_optional(&s.db)
        .await?;
    if matches!(enabled, Some(Some(_))) {
        return Err(ApiError::conflict("Two-factor authentication is already on"));
    }
    let mut secret = Vec::from(*uuid::Uuid::new_v4().as_bytes());
    secret.extend_from_slice(&uuid::Uuid::new_v4().as_bytes()[..4]);
    let encoded = base32(&secret);
    let sealed = crate::connections::seal(&s.config, &encoded)?;
    sqlx::query("INSERT INTO admin_mfa(user_id,secret_enc,last_step,recovery_hashes,created_at) VALUES($1,$2,0,'[]',$3) ON CONFLICT(user_id) DO UPDATE SET secret_enc=excluded.secret_enc,last_step=0,created_at=excluded.created_at")
        .bind(&claims.sub)
        .bind(sealed)
        .bind(now())
        .execute(&s.db)
        .await?;
    let label = format!("R9-CLOUD:{}", claims.email);
    let mut uri = url::Url::parse("otpauth://totp/").map_err(anyhow::Error::from)?;
    uri.set_path(&format!("/{label}"));
    uri.query_pairs_mut()
        .append_pair("secret", &encoded)
        .append_pair("issuer", "R9-CLOUD")
        .append_pair("digits", "6")
        .append_pair("period", "30");
    Ok(Json(json!({"secret": encoded, "otpauthUri": uri.as_str()})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MfaVerify {
    code: String,
    refresh_token: String,
}

/// `POST /v1/admin/mfa/verify`: check a code (or a recovery code), turn MFA on if
/// this finishes enrolment, mark the Admin Web session verified and rotate its tokens.
pub async fn mfa_verify(
    State(s): State<AppState>,
    headers: HeaderMap,
    AnyStaff(claims, _): AnyStaff,
    Json(input): Json<MfaVerify>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let info = vps_auth::client_info(&s, &headers);
    if mfa_failures(&s, &claims.sub).await? >= 5 {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", "Too many attempts. Try again in a few minutes.".into()));
    }
    let row = sqlx::query("SELECT secret_enc,enabled_at,last_step,recovery_hashes FROM admin_mfa WHERE user_id=$1")
        .bind(&claims.sub)
        .fetch_optional(&s.db)
        .await?
        .ok_or_else(|| ApiError::bad("Set up two-factor authentication first"))?;
    let secret = crate::connections::unseal(&s.config, &row.try_get::<String, _>("secret_enc")?)?;
    let secret = base32_decode(&secret).ok_or_else(|| ApiError::config("Two-factor secret"))?;
    let enabled = row.try_get::<Option<i64>, _>("enabled_at")?.is_some();
    let last_step: i64 = row.try_get("last_step")?;
    let mut recovery: Vec<String> = serde_json::from_str(&row.try_get::<String, _>("recovery_hashes")?).unwrap_or_default();
    let step = verify_totp(&secret, &input.code, chrono::Utc::now().timestamp(), last_step);
    let used_recovery = step.is_none() && enabled && {
        let wanted = recovery_hash(&input.code);
        let before = recovery.len();
        recovery.retain(|h| h != &wanted);
        recovery.len() < before
    };
    if step.is_none() && !used_recovery {
        vps_auth::record_event(&s, Some(&claims.sub), "mfa", false, vps_auth::ADMIN_CLIENT, &info, "code").await;
        return Err(ApiError(StatusCode::UNAUTHORIZED, "MFA_INVALID", "That code is not valid. Check your authenticator app and try again.".into()));
    }
    let mut fresh_codes = Vec::new();
    if !enabled {
        for _ in 0..8 {
            let raw = uuid::Uuid::new_v4().simple().to_string();
            fresh_codes.push(format!("{}-{}", &raw[..5], &raw[5..10]));
        }
        recovery = fresh_codes.iter().map(|c| recovery_hash(c)).collect();
    }
    let mut tx = s.db.begin().await?;
    let at = now();
    let step_sql = step.map(|v| v.to_string()).unwrap_or_else(|| "last_step".into());
    sqlx::query(&format!("UPDATE admin_mfa SET enabled_at=COALESCE(enabled_at,$1),last_step={step_sql},recovery_hashes=$2 WHERE user_id=$3"))
        .bind(at)
        .bind(serde_json::to_string(&recovery).map_err(anyhow::Error::from)?)
        .bind(&claims.sub)
        .execute(&mut *tx)
        .await?;
    if !vps_auth_valid(&input.refresh_token) {
        return Err(ApiError::unauthenticated());
    }
    let session = sqlx::query("DELETE FROM login_sessions WHERE token_hash=$1 AND user_id=$2 AND client_kind=$3 AND expires_at>=$4 RETURNING expires_at,client_kind,user_agent,ip_hash,created_at,mfa_at")
        .bind(vps_auth::hash(&input.refresh_token))
        .bind(&claims.sub)
        .bind(vps_auth::ADMIN_CLIENT)
        .bind(chrono::Utc::now().timestamp())
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(ApiError::unauthenticated)?;
    let mut meta = vps_auth::session_meta(&session)?;
    meta.mfa_at = Some(at);
    let tokens = vps_auth::issue(&s, &mut tx, &claims.sub, session.try_get("expires_at")?, &meta).await?;
    if !enabled {
        audit(&mut tx, &claims.sub, "mfa.enable", &claims.sub, json!({}), json!({}), "Two-factor authentication turned on").await?;
    } else if used_recovery {
        audit(&mut tx, &claims.sub, "mfa.recovery_code", &claims.sub, json!({}), json!({"remaining": recovery.len()}), "Recovery code used").await?;
    }
    tx.commit().await?;
    vps_auth::record_event(&s, Some(&claims.sub), "mfa", true, vps_auth::ADMIN_CLIENT, &info, if used_recovery { "recovery" } else { "code" }).await;
    Ok((StatusCode::OK, Json(json!({"tokens": tokens, "recoveryCodes": fresh_codes}))))
}

fn vps_auth_valid(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn base32_decode(value: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits = 0;
    for c in value.bytes() {
        let v = BASE32.iter().position(|&b| b == c.to_ascii_uppercase())? as u32;
        buffer = (buffer << 5) | v;
        bits += 5;
        if bits >= 8 {
            out.push((buffer >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

/// `POST /v1/admin/mfa/disable`: only from a session already verified with MFA.
pub async fn mfa_disable(
    State(s): State<AppState>,
    AnyStaff(claims, _): AnyStaff,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<Value>> {
    if claims.amr != "mfa" {
        return Err(rbac::mfa_required());
    }
    reason(&input.reason)?;
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM admin_mfa WHERE user_id=$1").bind(&claims.sub).execute(&mut *tx).await?;
    audit(&mut tx, &claims.sub, "mfa.disable", &claims.sub, json!({}), json!({}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

/// `POST /v1/admin/members/{user}/mfa-reset`: the Owner clears a lost authenticator.
pub async fn mfa_reset(
    State(s): State<AppState>,
    Staff(actor, role, ..): Staff<perm::SecurityManage>,
    Path(user): Path<String>,
    Json(input): Json<ReasonInput>,
) -> ApiResult<Json<Value>> {
    if role != Role::Owner || user == actor.sub {
        return Err(ApiError::forbidden());
    }
    valid_user_id(&user)?;
    reason(&input.reason)?;
    let mut tx = s.db.begin().await?;
    let removed = sqlx::query("DELETE FROM admin_mfa WHERE user_id=$1").bind(&user).execute(&mut *tx).await?.rows_affected();
    if removed == 0 {
        return Err(ApiError::not_found());
    }
    sqlx::query("DELETE FROM login_sessions WHERE user_id=$1 AND client_kind=$2")
        .bind(&user)
        .bind(vps_auth::ADMIN_CLIENT)
        .execute(&mut *tx)
        .await?;
    audit(&mut tx, &actor.sub, "mfa.reset", &user, json!({}), json!({}), &input.reason).await?;
    tx.commit().await?;
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totp_matches_rfc6238_vectors() {
        // RFC 6238 appendix B, SHA-1 secret "12345678901234567890", 8-digit values mod 10^6.
        let secret = b"12345678901234567890";
        assert_eq!(totp(secret, 59 / 30), 287082);
        assert_eq!(totp(secret, 1111111109 / 30), 81804);
        assert_eq!(totp(secret, 1234567890 / 30), 5924);
        assert_eq!(totp(secret, 2000000000 / 30), 279037);
    }

    #[test]
    fn totp_rejects_replay_and_far_steps() {
        let secret = b"12345678901234567890";
        let now = 1_700_000_000;
        let code = format!("{:06}", totp(secret, now / 30));
        let step = verify_totp(secret, &code, now, 0).unwrap();
        assert!(verify_totp(secret, &code, now, step).is_none(), "same code twice");
        let old = format!("{:06}", totp(secret, now / 30 - 5));
        assert!(verify_totp(secret, &old, now, 0).is_none());
        assert!(verify_totp(secret, "12345", now, 0).is_none());
    }

    #[test]
    fn base32_round_trips() {
        let bytes = b"hello admin web 123";
        assert_eq!(base32_decode(&base32(bytes)).unwrap(), bytes);
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
    }

    #[test]
    fn redacts_secrets_and_neutralises_csv_formulas() {
        let value = redact(json!({"clientSecret":"x","nested":{"refresh_token":"y","name":"ok"},"apiKey":"z"}));
        assert_eq!(value, json!({"clientSecret":"[redacted]","nested":{"refresh_token":"[redacted]","name":"ok"},"apiKey":"[redacted]"}));
        assert_eq!(csv_cell("=HYPERLINK()"), "\"'=HYPERLINK()\"");
        assert_eq!(csv_cell("a\"b"), "\"a\"\"b\"");
    }
}
