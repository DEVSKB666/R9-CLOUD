//! Realtime admin events.
//!
//! * `admin_events` is the persistent store. Ids come from `admin_event_clock`
//!   inside the writing transaction, so id order is commit order.
//! * Every `audit_log` insert produces events through a database trigger, which
//!   covers every writer (API, workers, the Drive outbox) without touching them.
//! * One poller per API process reads new rows every 500 ms and fans them out to
//!   all SSE connections through a broadcast channel; it runs only while someone
//!   is connected.
//! * `GET /v1/admin/stream` replays from `Last-Event-ID`, filters each event by
//!   the connection's permissions and ends when the access token expires, so the
//!   client reconnects (and is re-authorised) with a fresh token.
use crate::{
    error::ApiResult,
    rbac::{AnyStaff, Perm, Role},
    routes::now,
    AppState,
};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    response::sse::{Event, KeepAlive, Sse},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::sync::broadcast;

/// Events kept for replay.
pub const RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const REPLAY_LIMIT: i64 = 1000;

#[derive(Clone, Debug)]
pub struct AdminEvent {
    /// `None` for ephemeral events (metrics, queue stats) that are never stored.
    pub id: Option<i64>,
    pub kind: String,
    pub resource_type: String,
    pub resource_id: String,
    pub perm: Perm,
    pub payload: Value,
    pub created_at: i64,
}

impl AdminEvent {
    fn to_sse(&self) -> Event {
        let data = json!({
            "id": self.id,
            "type": self.kind,
            "resourceType": self.resource_type,
            "resourceId": self.resource_id,
            "payload": self.payload,
            "createdAt": self.created_at,
        });
        let event = Event::default().event(self.kind.clone()).data(data.to_string());
        match self.id {
            Some(id) => event.id(id.to_string()),
            None => event,
        }
    }
}

pub struct Hub {
    tx: broadcast::Sender<Arc<AdminEvent>>,
    polling: AtomicBool,
}

impl Default for Hub {
    fn default() -> Self {
        Self { tx: broadcast::channel(1024).0, polling: AtomicBool::new(false) }
    }
}

impl Hub {
    /// Subscribe and make sure the shared poller is running.
    pub fn subscribe(&self, s: &AppState) -> broadcast::Receiver<Arc<AdminEvent>> {
        let rx = self.tx.subscribe();
        if !self.polling.swap(true, Ordering::SeqCst) {
            tokio::spawn(poll(s.clone()));
        }
        rx
    }
    /// Fan out an event that is not stored (metrics, queue statistics).
    pub fn publish_ephemeral(&self, kind: &str, perm: Perm, payload: Value) {
        if self.tx.receiver_count() > 0 {
            let _ = self.tx.send(Arc::new(AdminEvent {
                id: None,
                kind: kind.into(),
                resource_type: String::new(),
                resource_id: String::new(),
                perm,
                payload,
                created_at: now(),
            }));
        }
    }
    pub fn listeners(&self) -> usize {
        self.tx.receiver_count()
    }
}

fn row_event(row: &sqlx::any::AnyRow) -> ApiResult<AdminEvent> {
    let perm: String = row.try_get("perm")?;
    Ok(AdminEvent {
        id: Some(row.try_get("id")?),
        kind: row.try_get("type")?,
        resource_type: row.try_get("resource_type")?,
        resource_id: row.try_get("resource_id")?,
        // Unknown permissions fail closed: only the Owner sees them.
        perm: Perm::parse(&perm).unwrap_or(Perm::BackupsRestore),
        payload: serde_json::from_str(&row.try_get::<String, _>("payload")?).unwrap_or(Value::Null),
        created_at: row.try_get("created_at")?,
    })
}

async fn latest_id(s: &AppState) -> ApiResult<i64> {
    Ok(sqlx::query_scalar::<_, Option<i64>>("SELECT MAX(id) FROM admin_events")
        .fetch_one(&s.db)
        .await?
        .unwrap_or(0))
}

async fn poll(s: AppState) {
    let hub = s.events.clone();
    let mut last = latest_id(&s).await.unwrap_or(0);
    let mut idle = 0u32;
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if hub.listeners() == 0 {
            idle += 1;
            // Stop after ~30 s without listeners; the next subscriber restarts it.
            if idle >= 60 {
                hub.polling.store(false, Ordering::SeqCst);
                if hub.listeners() == 0 || hub.polling.swap(true, Ordering::SeqCst) {
                    return;
                }
                idle = 0;
            }
            continue;
        }
        idle = 0;
        let rows = sqlx::query("SELECT id,type,resource_type,resource_id,perm,payload,created_at FROM admin_events WHERE id>$1 ORDER BY id LIMIT 500")
            .bind(last)
            .fetch_all(&s.db)
            .await;
        match rows {
            Ok(rows) => {
                for row in &rows {
                    if let Ok(event) = row_event(row) {
                        last = last.max(event.id.unwrap_or(last));
                        let _ = hub.tx.send(Arc::new(event));
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "admin event poll failed"),
        }
    }
}

/// Store one event inside the caller's transaction.
pub async fn emit(
    tx: &mut sqlx::Transaction<'_, sqlx::Any>,
    kind: &str,
    resource_type: &str,
    resource_id: &str,
    perm: Perm,
    payload: Value,
) -> ApiResult<i64> {
    let id: i64 = sqlx::query_scalar("UPDATE admin_event_clock SET value=value+1 WHERE id=1 RETURNING value")
        .fetch_one(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO admin_events(id,type,resource_type,resource_id,perm,payload,created_at) VALUES($1,$2,$3,$4,$5,$6,$7)")
        .bind(id)
        .bind(kind)
        .bind(resource_type)
        .bind(resource_id)
        .bind(perm.as_str())
        .bind(payload.to_string())
        .bind(now())
        .execute(&mut **tx)
        .await?;
    Ok(id)
}

/// Store one event in its own transaction (for background monitors).
pub async fn emit_now(s: &AppState, kind: &str, resource_type: &str, resource_id: &str, perm: Perm, payload: Value) -> ApiResult<i64> {
    let mut tx = s.db.begin().await?;
    let id = emit(&mut tx, kind, resource_type, resource_id, perm, payload).await?;
    tx.commit().await?;
    Ok(id)
}

/// Delete events older than the retention window.
pub async fn prune(s: &AppState) -> ApiResult<u64> {
    Ok(sqlx::query("DELETE FROM admin_events WHERE created_at<$1")
        .bind(now() - RETENTION_MS)
        .execute(&s.db)
        .await?
        .rows_affected())
}

// ------------------------------------------------------------ audit trigger

/// Domain event type, resource type and permission for an audit action, as SQL.
/// Kept in one place so both dialects and the docs agree.
fn mapping(action: &str) -> (String, String, String) {
    let kind = format!(
        "CASE WHEN {a} LIKE 'account.%' THEN 'user.updated' \
         WHEN {a} LIKE 'session.%' THEN 'session.ended' \
         WHEN {a} LIKE 'staff.%' OR {a} LIKE 'mfa.%' THEN 'staff.updated' \
         WHEN {a} LIKE 'credits.%' OR {a} LIKE 'plan.%' OR {a} LIKE 'charge.%' OR {a} LIKE 'invoice.%' OR {a} LIKE 'checkout.%' OR {a} LIKE 'customer.%' THEN 'billing.updated' \
         WHEN {a} LIKE 'pack%' THEN 'pack.updated' \
         WHEN {a} LIKE 'artist.%' THEN 'artist.updated' \
         WHEN {a} LIKE 'source%' OR {a} LIKE 'drive%' OR {a} LIKE 'sampledrive%' OR {a} LIKE 'archive%' THEN 'source.updated' \
         WHEN {a} LIKE 'settings.%' OR {a} LIKE 'flag.%' THEN 'settings.updated' \
         WHEN {a} LIKE 'job%' THEN 'job.updated' \
         WHEN {a} LIKE 'notification%' THEN 'notification.updated' \
         WHEN {a} LIKE 'release%' THEN 'release.updated' \
         WHEN {a} LIKE 'plugin%' THEN 'plugin.updated' \
         WHEN {a} LIKE 'project%' THEN 'project.updated' \
         WHEN {a} LIKE 'storage%' THEN 'storage.updated' \
         WHEN {a} LIKE 'backup%' THEN 'backup.updated' \
         WHEN {a} LIKE 'audit.%' THEN 'audit.exported' \
         ELSE 'library.updated' END",
        a = action
    );
    let resource = format!(
        "CASE WHEN {a} LIKE 'account.%' OR {a} LIKE 'session.%' OR {a} LIKE 'staff.%' OR {a} LIKE 'mfa.%' OR {a} LIKE 'credits.%' THEN 'user' \
         WHEN {a} LIKE 'pack%' THEN 'pack' WHEN {a} LIKE 'artist.%' THEN 'artist' \
         WHEN {a} LIKE 'source%' OR {a} LIKE 'drive%' OR {a} LIKE 'sampledrive%' OR {a} LIKE 'archive%' THEN 'source' \
         WHEN {a} LIKE 'settings.%' OR {a} LIKE 'flag.%' THEN 'setting' WHEN {a} LIKE 'job%' THEN 'job' \
         WHEN {a} LIKE 'release%' THEN 'release' WHEN {a} LIKE 'plugin%' THEN 'plugin' WHEN {a} LIKE 'project%' THEN 'project' WHEN {a} LIKE 'backup%' THEN 'backup' \
         WHEN {a} LIKE 'notification%' THEN 'notification' WHEN {a} LIKE 'storage%' THEN 'storage' \
         WHEN {a} LIKE 'plan.%' OR {a} LIKE 'charge.%' OR {a} LIKE 'invoice.%' OR {a} LIKE 'checkout.%' OR {a} LIKE 'customer.%' THEN 'billing' \
         WHEN {a} LIKE 'audit.%' THEN 'audit' ELSE 'asset' END",
        a = action
    );
    let perm = format!(
        "CASE WHEN {a} LIKE 'account.%' OR {a} LIKE 'session.%' THEN 'users.read' \
         WHEN {a} LIKE 'staff.%' OR {a} LIKE 'mfa.%' THEN 'security.manage' \
         WHEN {a} LIKE 'credits.%' OR {a} LIKE 'plan.%' OR {a} LIKE 'charge.%' OR {a} LIKE 'invoice.%' OR {a} LIKE 'checkout.%' OR {a} LIKE 'customer.%' THEN 'billing.manage' \
         WHEN {a} LIKE 'audit.%' THEN 'audit.read' \
         ELSE 'admin.read' END",
        a = action
    );
    (kind, resource, perm)
}

pub fn audit_trigger_sqlite() -> String {
    let (kind, resource, perm) = mapping("NEW.action");
    let body = "json_object('action',NEW.action,'actorId',NEW.actor_id,'targetId',NEW.target_id,'auditId',NEW.id)";
    format!(
        "DROP TRIGGER IF EXISTS admin_events_from_audit;
CREATE TRIGGER admin_events_from_audit AFTER INSERT ON audit_log BEGIN
 UPDATE admin_event_clock SET value=value+1 WHERE id=1;
 INSERT INTO admin_events(id,type,resource_type,resource_id,perm,payload,created_at) SELECT value,'audit.created','audit',NEW.id,'audit.read',{body},NEW.created_at FROM admin_event_clock WHERE id=1;
 UPDATE admin_event_clock SET value=value+1 WHERE id=1;
 INSERT INTO admin_events(id,type,resource_type,resource_id,perm,payload,created_at) SELECT value,{kind},{resource},NEW.target_id,{perm},{body},NEW.created_at FROM admin_event_clock WHERE id=1;
END;"
    )
}

pub fn audit_trigger_postgres() -> String {
    let (kind, resource, perm) = mapping("NEW.action");
    let body = "json_build_object('action',NEW.action,'actorId',NEW.actor_id,'targetId',NEW.target_id,'auditId',NEW.id)::text";
    format!(
        "CREATE OR REPLACE FUNCTION admin_events_from_audit() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE n BIGINT;
BEGIN
  UPDATE admin_event_clock SET value=value+1 WHERE id=1 RETURNING value INTO n;
  INSERT INTO admin_events(id,type,resource_type,resource_id,perm,payload,created_at) VALUES (n,'audit.created','audit',NEW.id,'audit.read',{body},NEW.created_at);
  UPDATE admin_event_clock SET value=value+1 WHERE id=1 RETURNING value INTO n;
  INSERT INTO admin_events(id,type,resource_type,resource_id,perm,payload,created_at) VALUES (n,{kind},{resource},NEW.target_id,{perm},{body},NEW.created_at);
  RETURN NEW;
END $$;
DROP TRIGGER IF EXISTS admin_events_from_audit ON audit_log;
CREATE TRIGGER admin_events_from_audit AFTER INSERT ON audit_log FOR EACH ROW EXECUTE FUNCTION admin_events_from_audit();"
    )
}

// ------------------------------------------------------------ SSE

#[derive(Deserialize)]
pub struct StreamQuery {
    /// Fallback for clients that cannot set `Last-Event-ID` on the first connect.
    since: Option<i64>,
}

fn visible(role: Role, event: &AdminEvent) -> bool {
    role.can(event.perm)
}

/// `GET /v1/admin/stream`: the shared realtime feed for one browser session.
pub async fn stream(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<StreamQuery>,
    AnyStaff(claims, role): AnyStaff,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>>> {
    let since = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<i64>().ok())
        .or(q.since)
        .filter(|v| *v >= 0);
    // Subscribe before reading the replay so nothing falls between the two.
    let mut rx = s.events.subscribe(&s);
    let head = latest_id(&s).await?;
    let mut replay = Vec::new();
    let mut resync = false;
    if let Some(since) = since {
        if since > head {
            // The client is ahead of this database (restored backup): start over.
            resync = true;
        } else if since < head {
            let oldest: Option<i64> = sqlx::query_scalar("SELECT MIN(id) FROM admin_events").fetch_one(&s.db).await?;
            if oldest.is_some_and(|oldest| since + 1 < oldest) {
                resync = true;
            } else {
                let rows = sqlx::query("SELECT id,type,resource_type,resource_id,perm,payload,created_at FROM admin_events WHERE id>$1 AND id<=$2 ORDER BY id LIMIT $3")
                    .bind(since)
                    .bind(head)
                    .bind(REPLAY_LIMIT + 1)
                    .fetch_all(&s.db)
                    .await?;
                if rows.len() as i64 > REPLAY_LIMIT {
                    resync = true;
                } else {
                    for row in &rows {
                        replay.push(row_event(row)?);
                    }
                }
            }
        }
    }
    let expires_at = tokio::time::Instant::now()
        + Duration::from_secs(claims.exp.saturating_sub(chrono::Utc::now().timestamp().max(0) as u64));
    let stream = async_stream::stream! {
        let mut last_sent = since.unwrap_or(head);
        if resync || since.is_none() {
            // `hello`/`resync` carry the head id: the client refetches its views
            // and resumes from here.
            last_sent = head;
            let kind = if resync { "resync" } else { "hello" };
            yield Ok(Event::default().event(kind).id(head.to_string())
                .data(json!({"type":kind,"lastId":head,"role":role.as_str(),"serverTime":now()}).to_string()));
        } else {
            yield Ok(Event::default().event("ready").data(json!({"type":"ready","lastId":head,"replayed":replay.len()}).to_string()));
        }
        for event in replay {
            if let Some(id) = event.id { last_sent = last_sent.max(id); }
            if visible(role, &event) { yield Ok(event.to_sse()); }
        }
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(expires_at) => {
                    yield Ok(Event::default().event("reauth").data(json!({"type":"reauth"}).to_string()));
                    break;
                }
                received = rx.recv() => match received {
                    Ok(event) => {
                        if let Some(id) = event.id {
                            if id <= last_sent { continue; }
                            last_sent = id;
                        }
                        if visible(role, &event) { yield Ok(event.to_sse()); }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Too slow to keep up: tell the client to refetch.
                        yield Ok(Event::default().event("resync").id(last_sent.to_string())
                            .data(json!({"type":"resync","lastId":last_sent}).to_string()));
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    };
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("heartbeat")))
}

/// `GET /v1/admin/events?since=&limit=`: the same feed as JSON, for fallback polling.
#[derive(Deserialize)]
pub struct PollQuery {
    since: Option<i64>,
    limit: Option<i64>,
}
pub async fn poll_events(
    State(s): State<AppState>,
    AnyStaff(_, role): AnyStaff,
    Query(q): Query<PollQuery>,
) -> ApiResult<axum::Json<Value>> {
    let head = latest_id(&s).await?;
    let since = q.since.unwrap_or(head).max(0);
    let limit = q.limit.unwrap_or(200).clamp(1, 500);
    let oldest: Option<i64> = sqlx::query_scalar("SELECT MIN(id) FROM admin_events").fetch_one(&s.db).await?;
    if since > head || oldest.is_some_and(|oldest| since + 1 < oldest) {
        return Ok(axum::Json(json!({"events": [], "lastId": head, "resync": true})));
    }
    let rows = sqlx::query("SELECT id,type,resource_type,resource_id,perm,payload,created_at FROM admin_events WHERE id>$1 ORDER BY id LIMIT $2")
        .bind(since)
        .bind(limit)
        .fetch_all(&s.db)
        .await?;
    let mut last = since;
    let mut events = Vec::new();
    for row in &rows {
        let event = row_event(row)?;
        last = event.id.unwrap_or(last);
        if visible(role, &event) {
            events.push(json!({"id":event.id,"type":event.kind,"resourceType":event.resource_type,"resourceId":event.resource_id,"payload":event.payload,"createdAt":event.created_at}));
        }
    }
    Ok(axum::Json(json!({"events": events, "lastId": last, "resync": false, "more": rows.len() as i64 == limit})))
}
