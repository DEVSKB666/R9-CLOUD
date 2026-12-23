//! The Server page: containers, host services, network, CDN, live and with alerts.
//!
//! Everything about Docker comes from the host agent (`host_agent`); this module
//! never touches the Docker socket. Starting, stopping or restarting a container
//! is for the Owner only, signed in with a second factor, with a reason, and is
//! audited and announced.
use crate::{
    error::{ApiError, ApiResult},
    rbac::{perm, Perm, Role, Staff},
    AppState,
};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::Duration,
};

/// Containers whose loss takes R9 CLOUD (or another site on the host) down:
/// acting on them needs their name typed again.
const CRITICAL: &[&str] = &["api", "media", "postgres", "tunnel", "admin", "9router", "umami-db", "mysql", "wordpress"];
/// Stopping these would cut the Owner off from this page, so only restart is offered.
const NO_STOP: &[&str] = &["api", "tunnel", "agent"];
/// Five minutes of 5-second samples.
const HOT_SAMPLES: u32 = 60;
/// Background workers: their CPU limit is there to hold them back, so a full
/// limit while a batch runs is normal. Only an hour of it is worth a look.
const BATCH: &[&str] = &["covers", "worker", "waveforms", "derive", "import", "catalog-previews"];
const BATCH_HOT_SAMPLES: u32 = 720;

fn is_batch(name: &str) -> bool {
    BATCH.contains(&name)
}

#[derive(Default)]
struct Seen {
    state: String,
    health: String,
    restarts: i64,
    oom: bool,
    cpu_hot: u32,
    mem_hot: u32,
}

#[derive(Default)]
struct Ops {
    view: Value,
    error: String,
    last: HashMap<String, (i64, u64, u64)>,
    seen: HashMap<String, Seen>,
    service_oom: HashMap<String, u64>,
    expected: HashMap<String, i64>,
    acted: HashMap<String, i64>,
    cloudflare: Value,
    cloudflare_error: String,
    cloudflare_at: i64,
}

fn ops() -> &'static Mutex<Ops> {
    static O: OnceLock<Mutex<Ops>> = OnceLock::new();
    O.get_or_init(|| Mutex::new(Ops::default()))
}

/// The short service name a person would use: "api", "9router", "umami-db".
pub(crate) fn short_name(container: &Value) -> String {
    let service = container["service"].as_str().unwrap_or("");
    if !service.is_empty() && container["project"] == "samplevault-owner" {
        return service.to_owned();
    }
    container["name"].as_str().unwrap_or("").to_owned()
}

pub(crate) fn is_critical(name: &str) -> bool {
    CRITICAL.iter().any(|c| name == *c || name.contains(c))
}

fn hot(used: f64, limit: Option<f64>) -> bool {
    limit.is_some_and(|l| l > 0.0 && used / l >= 0.9)
}

/// Add per-second network rates and remember the counters for next time.
fn with_rates(snapshot: &Value, last: &mut HashMap<String, (i64, u64, u64)>) -> Vec<Value> {
    let at = snapshot["at"].as_i64().unwrap_or(0);
    let mut out = Vec::new();
    for c in snapshot["containers"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let id = c["id"].as_str().unwrap_or("").to_owned();
        let (rx, tx) = (c["netRx"].as_u64().unwrap_or(0), c["netTx"].as_u64().unwrap_or(0));
        let (rx_rate, tx_rate) = match last.get(&id) {
            Some((t, r, x)) if at > *t && rx >= *r && tx >= *x => {
                let secs = (at - t) as f64 / 1000.0;
                ((rx - r) as f64 / secs, (tx - x) as f64 / secs)
            }
            _ => (0.0, 0.0),
        };
        last.insert(id, (at, rx, tx));
        let mut c = c.clone();
        c["short"] = json!(short_name(&c));
        c["critical"] = json!(is_critical(&short_name(&c)));
        c["rxRate"] = json!(rx_rate.round());
        c["txRate"] = json!(tx_rate.round());
        out.push(c);
    }
    last.retain(|id, _| out.iter().any(|c| c["id"] == id.as_str()));
    out
}

/// Alerts from one snapshot compared with the one before.
fn alerts(ops: &mut Ops, containers: &[Value], services: &[Value], now: i64) -> Vec<(String, &'static str, String, String)> {
    let mut out = Vec::new();
    let first = ops.seen.is_empty();
    for c in containers {
        let id = c["id"].as_str().unwrap_or("").to_owned();
        let name = c["short"].as_str().unwrap_or("").to_owned();
        let state = c["state"].as_str().unwrap_or("").to_owned();
        let health = c["health"].as_str().unwrap_or("").to_owned();
        let restarts = c["restarts"].as_i64().unwrap_or(0);
        let oom = c["oomKilled"].as_bool().unwrap_or(false);
        let expected = ops.expected.get(&id).is_some_and(|at| now - at < 120_000);
        let cpu_limit = c["cpuLimit"].as_f64().map(|l| l * 100.0);
        let mem_limit = c["memLimit"].as_f64();
        let seen = ops.seen.entry(id.clone()).or_default();
        if !first && !seen.state.is_empty() {
            if seen.state == "running" && state != "running" && !expected {
                out.push((format!("container-down:{id}"), "critical", format!("{name} หยุดทำงาน"), format!("Container {name} เปลี่ยนจาก running เป็น {state} (exit code {})", c["exitCode"])));
            }
            if restarts > seen.restarts && !expected {
                out.push((format!("container-restart:{id}"), "warning", format!("{name} รีสตาร์ตเอง"), format!("Docker รีสตาร์ต {name} แล้ว {restarts} ครั้ง ตรวจดูว่าโปรแกรมล่มหรือไม่")));
            }
            if oom && !seen.oom {
                out.push((format!("container-oom:{id}"), "critical", format!("{name} แรมไม่พอ (OOM)"), format!("ระบบฆ่า {name} เพราะใช้แรมเกิน limit")));
            }
            if health == "unhealthy" && seen.health != "unhealthy" {
                out.push((format!("container-unhealthy:{id}"), "critical", format!("{name} ไม่ผ่าน health check"), format!("Docker รายงานว่า {name} unhealthy")));
            }
        }
        seen.cpu_hot = if state == "running" && hot(c["cpu"].as_f64().unwrap_or(0.0), cpu_limit) { seen.cpu_hot + 1 } else { 0 };
        seen.mem_hot = if state == "running" && hot(c["mem"].as_f64().unwrap_or(0.0), mem_limit) { seen.mem_hot + 1 } else { 0 };
        if is_batch(&name) {
            if seen.cpu_hot == BATCH_HOT_SAMPLES {
                out.push((format!("container-cpu:{id}"), "info", format!("{name} ทำงานเต็ม CPU limit มา 1 ชั่วโมง"), format!("{name} เป็นงานเบื้องหลังที่ถูกจำกัด CPU ไว้ การใช้เต็ม limit ระหว่างทำงานชุดใหญ่เป็นเรื่องปกติ แต่ต่อเนื่อง 1 ชั่วโมงแล้ว ลองดูว่ามีงานค้างหรือวนซ้ำหรือไม่")));
            }
        } else if seen.cpu_hot == HOT_SAMPLES {
            out.push((format!("container-cpu:{id}"), "warning", format!("{name} ใช้ CPU เกิน 90%"), format!("{name} ใช้ CPU เกิน 90% ของ limit ต่อเนื่อง 5 นาที")));
        }
        if seen.mem_hot == HOT_SAMPLES {
            out.push((format!("container-mem:{id}"), "warning", format!("{name} ใช้แรมเกิน 90%"), format!("{name} ใช้แรมเกิน 90% ของ limit ต่อเนื่อง 5 นาที เสี่ยงถูก OOM")));
        }
        seen.state = state;
        seen.health = health;
        seen.restarts = restarts;
        seen.oom = oom;
    }
    ops.seen.retain(|id, _| containers.iter().any(|c| c["id"] == id.as_str()));
    for s in services {
        let name = s["name"].as_str().unwrap_or("").to_owned();
        let kills = s["oomKills"].as_u64().unwrap_or(0);
        if let Some(before) = ops.service_oom.insert(name.clone(), kills) {
            if kills > before {
                out.push((format!("service-oom:{name}"), "critical", format!("{name} ถูกฆ่าเพราะแรมหมด"), format!("ระบบฆ่า process ของ {name} (OOM) แล้ว {kills} ครั้ง")));
            }
        }
    }
    out
}

/// People listening right now, and what the CDN carries.
async fn cdn(s: &AppState, containers: &[Value]) -> Value {
    let since = crate::routes::now() - 5 * 60_000;
    let listeners: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT user_id) FROM usage_events WHERE created_at>=$1").bind(since).fetch_one(&s.db).await.unwrap_or(0);
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM usage_events WHERE created_at>=$1").bind(since).fetch_one(&s.db).await.unwrap_or(0);
    let rate = |service: &str, field: &str| containers.iter().find(|c| c["short"] == service).and_then(|c| c[field].as_f64()).unwrap_or(0.0);
    json!({
        "listeners": listeners,
        "events5m": events,
        // Media sends audio and artwork to the tunnel; the tunnel sends everything to Cloudflare.
        "mediaOut": rate("media", "txRate"),
        "apiOut": rate("api", "txRate"),
        "edgeOut": rate("tunnel", "txRate"),
        "edgeIn": rate("tunnel", "rxRate"),
    })
}

/// Whether the desktop app should warn its users.
pub(crate) fn service_status() -> &'static str {
    let ops = ops().lock().unwrap();
    let down = ops.view["containers"].as_array().is_some_and(|all| {
        all.iter().any(|c| ["api", "media", "tunnel"].contains(&c["short"].as_str().unwrap_or("")) && (c["state"] != "running" || c["health"] == "unhealthy"))
    });
    if down {
        "degraded"
    } else {
        "ok"
    }
}

pub(crate) async fn tick(s: &AppState, watching: bool) {
    let now = crate::routes::now();
    let result = crate::host_agent::call("GET", "/snapshot").await;
    let (raised, payload) = {
        let mut guard = ops().lock().unwrap();
        let ops = &mut *guard;
        match result {
            Ok(snapshot) => {
                ops.error.clear();
                let containers = with_rates(&snapshot, &mut ops.last);
                let services = snapshot["services"].as_array().cloned().unwrap_or_default();
                let raised = alerts(ops, &containers, &services, now);
                ops.view = json!({ "at": snapshot["at"], "containers": containers, "services": services, "totals": snapshot["totals"] });
                (raised, ops.view.clone())
            }
            Err(error) => {
                ops.error = error.to_string();
                (vec![], Value::Null)
            }
        }
    };
    for (key, severity, title, body) in raised {
        let _ = crate::admin_modules::raise(s, "server", severity, &title, &body, ("server", "host"), Perm::Read, &key).await;
    }
    if watching {
        let containers = payload["containers"].as_array().cloned().unwrap_or_default();
        let cdn = cdn(s, &containers).await;
        let error = ops().lock().unwrap().error.clone();
        s.events.publish_ephemeral(
            "server.updated",
            Perm::Read,
            json!({ "agent": { "connected": error.is_empty(), "error": error }, "snapshot": payload, "cdn": cdn, "host": s.host.sample(&s.config.cloud_data_dir) }),
        );
    }
}

/// Background: read the agent every 5 s (alerts need it even when nobody watches)
/// and Cloudflare once a minute.
pub fn start(s: AppState) {
    tokio::spawn(async move {
        let mut n: u64 = 0;
        loop {
            let watching = s.events.listeners() > 0;
            tick(&s, watching).await;
            if n % 12 == 0 {
                refresh_cloudflare(&s).await;
            }
            n += 1;
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
}

/// `GET /v1/admin/server`: the latest view, for a page that just opened.
pub async fn overview(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    let (view, error, cloudflare, cloudflare_error, cloudflare_at) = {
        let ops = ops().lock().unwrap();
        (ops.view.clone(), ops.error.clone(), ops.cloudflare.clone(), ops.cloudflare_error.clone(), ops.cloudflare_at)
    };
    let containers = view["containers"].as_array().cloned().unwrap_or_default();
    Ok(Json(json!({
        "agent": { "connected": error.is_empty() && !view.is_null(), "error": error },
        "snapshot": view,
        "cdn": cdn(&s, &containers).await,
        "host": s.host.sample(&s.config.cloud_data_dir),
        "cloudflare": { "configured": cloudflare_config(&s).await.is_some(), "error": cloudflare_error, "at": cloudflare_at, "data": cloudflare },
        "rules": { "critical": CRITICAL, "noStop": NO_STOP },
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionInput {
    reason: String,
    #[serde(default)]
    confirm: String,
}

/// `POST /v1/admin/server/containers/{id}/{action}`: Owner, with MFA, with a reason.
pub async fn act(State(s): State<AppState>, Staff(actor, role, ..): Staff<perm::SecurityManage>, Path((id, action)): Path<(String, String)>, Json(input): Json<ActionInput>) -> ApiResult<Json<Value>> {
    if role != Role::Owner {
        return Err(ApiError(StatusCode::FORBIDDEN, "OWNER_ONLY", "Only the Owner can start, stop or restart services".into()));
    }
    if !crate::host_agent::ACTIONS.contains(&action.as_str()) || id.len() != 12 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ApiError::bad("Unknown container action"));
    }
    let reason = input.reason.trim();
    if reason.chars().count() < 8 || reason.chars().count() > 300 {
        return Err(ApiError::bad("Give a reason of at least 8 characters"));
    }
    let now = crate::routes::now();
    let container = {
        let ops = ops().lock().unwrap();
        ops.view["containers"].as_array().and_then(|all| all.iter().find(|c| c["id"] == id.as_str()).cloned())
    }
    .ok_or_else(ApiError::not_found)?;
    let name = short_name(&container);
    if action == "stop" && NO_STOP.iter().any(|n| name == *n) {
        return Err(ApiError(StatusCode::CONFLICT, "WOULD_LOCK_OUT", format!("Stopping {name} would cut off this page; restart it instead")));
    }
    if is_critical(&name) && input.confirm.trim() != name {
        return Err(ApiError(StatusCode::PRECONDITION_REQUIRED, "CONFIRM_NAME", format!("Type {name} to confirm")));
    }
    {
        let mut ops = ops().lock().unwrap();
        if ops.acted.get(&id).is_some_and(|at| now - at < 60_000) {
            return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", "Wait a minute before acting on this service again".into()));
        }
        ops.acted.insert(id.clone(), now);
        ops.expected.insert(id.clone(), now);
    }
    crate::admin::audit_now(&s, &actor.sub, &format!("server.container.{action}"), &name, json!({ "container": container["name"], "image": container["image"] }), reason).await?;
    let result = crate::host_agent::call("POST", &format!("/containers/{id}/{action}")).await;
    let verb = match action.as_str() {
        "start" => "เปิด",
        "stop" => "ปิด",
        _ => "รีสตาร์ต",
    };
    match result {
        Ok(answer) => {
            let _ = crate::admin_modules::raise(&s, "server", "info", &format!("Owner {verb} {name}"), &format!("เหตุผล: {reason}"), ("server", &name), Perm::Read, "").await;
            Ok(Json(json!({ "ok": true, "changed": answer["changed"] })))
        }
        Err(error) => Err(ApiError(StatusCode::BAD_GATEWAY, "AGENT_FAILED", format!("Could not {action} {name}: {error}"))),
    }
}

// ------------------------------------------------------------------ Cloudflare

fn cloudflare_path(s: &AppState) -> std::path::PathBuf {
    s.config.cloud_data_dir.join("cloudflare.sealed")
}

async fn cloudflare_config(s: &AppState) -> Option<(String, String)> {
    let sealed = tokio::fs::read_to_string(cloudflare_path(s)).await.ok()?;
    let plain = crate::connections::unseal(&s.config, &sealed).ok()?;
    let v: Value = serde_json::from_str(&plain).ok()?;
    Some((v["token"].as_str()?.to_owned(), v["zone"].as_str()?.to_owned()))
}

pub(crate) fn valid_token(token: &str) -> bool {
    (30..=200).contains(&token.len()) && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub(crate) fn valid_zone(zone: &str) -> bool {
    zone.len() == 32 && zone.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloudflareInput {
    token: String,
    zone_id: String,
}

/// `PUT /v1/admin/connections/cloudflare`: a read-only Analytics token, sealed,
/// never shown back. An empty token removes it.
pub async fn set_cloudflare(State(s): State<AppState>, Staff(actor, ..): Staff<perm::SettingsWrite>, Json(input): Json<CloudflareInput>) -> ApiResult<Json<Value>> {
    let token = input.token.trim();
    if token.is_empty() {
        let _ = tokio::fs::remove_file(cloudflare_path(&s)).await;
        crate::admin::audit_now(&s, &actor.sub, "connections.cloudflare", "cloudflare", json!({ "configured": false }), "Removed the Cloudflare token").await?;
        ops().lock().unwrap().cloudflare = Value::Null;
        return Ok(Json(json!({ "configured": false })));
    }
    let zone = input.zone_id.trim().to_lowercase();
    if !valid_token(token) || !valid_zone(&zone) {
        return Err(ApiError::bad("Paste the API token and the 32-character Zone ID from Cloudflare"));
    }
    let sealed = crate::connections::seal(&s.config, &json!({ "token": token, "zone": zone }).to_string())?;
    tokio::fs::create_dir_all(&s.config.cloud_data_dir).await.map_err(anyhow::Error::from)?;
    tokio::fs::write(cloudflare_path(&s), sealed).await.map_err(anyhow::Error::from)?;
    crate::admin::audit_now(&s, &actor.sub, "connections.cloudflare", "cloudflare", json!({ "configured": true, "zone": zone }), "Saved the Cloudflare token").await?;
    let state = s.clone();
    tokio::spawn(async move { refresh_cloudflare(&state).await });
    Ok(Json(json!({ "configured": true })))
}

const CLOUDFLARE_QUERY: &str = r#"query($zone: String!, $since: Time!, $until: Time!) {
  viewer { zones(filter: {zoneTag: $zone}) {
    totals: httpRequestsAdaptiveGroups(limit: 1, filter: {datetime_geq: $since, datetime_lt: $until}) { count sum { edgeResponseBytes } }
    cache: httpRequestsAdaptiveGroups(limit: 10, filter: {datetime_geq: $since, datetime_lt: $until}, orderBy: [count_DESC]) { count dimensions { cacheStatus } sum { edgeResponseBytes } }
    status: httpRequestsAdaptiveGroups(limit: 12, filter: {datetime_geq: $since, datetime_lt: $until}, orderBy: [count_DESC]) { count dimensions { edgeResponseStatus } }
    countries: httpRequestsAdaptiveGroups(limit: 8, filter: {datetime_geq: $since, datetime_lt: $until}, orderBy: [count_DESC]) { count dimensions { clientCountryName } sum { edgeResponseBytes } }
    hosts: httpRequestsAdaptiveGroups(limit: 8, filter: {datetime_geq: $since, datetime_lt: $until}, orderBy: [count_DESC]) { count dimensions { clientRequestHTTPHost } sum { edgeResponseBytes } }
    series: httpRequestsAdaptiveGroups(limit: 60, filter: {datetime_geq: $since, datetime_lt: $until}, orderBy: [datetimeMinute_ASC]) { count dimensions { datetimeMinute } sum { edgeResponseBytes } }
  } }
}"#;

/// Cloudflare's GraphQL answer, reduced to what the page shows.
pub(crate) fn summarize_cloudflare(data: &Value) -> Value {
    let zone = &data["data"]["viewer"]["zones"][0];
    let rows = |k: &str| zone[k].as_array().cloned().unwrap_or_default();
    let bytes = |r: &Value| r["sum"]["edgeResponseBytes"].as_f64().unwrap_or(0.0);
    let total_requests = rows("totals").first().and_then(|r| r["count"].as_f64()).unwrap_or(0.0);
    let cached: f64 = rows("cache").iter().filter(|r| matches!(r["dimensions"]["cacheStatus"].as_str(), Some("hit" | "stale" | "updating" | "revalidated"))).map(|r| r["count"].as_f64().unwrap_or(0.0)).sum();
    let errors: f64 = rows("status").iter().filter(|r| r["dimensions"]["edgeResponseStatus"].as_i64().unwrap_or(0) >= 500).map(|r| r["count"].as_f64().unwrap_or(0.0)).sum();
    let list = |k: &str, dim: &str| -> Vec<Value> { rows(k).iter().map(|r| json!({ "name": r["dimensions"][dim], "requests": r["count"], "bytes": bytes(r) })).collect() };
    json!({
        "requests": total_requests,
        "bytes": rows("totals").first().map(bytes).unwrap_or(0.0),
        "cacheHit": if total_requests > 0.0 { cached / total_requests } else { 0.0 },
        "errors5xx": errors,
        "cache": list("cache", "cacheStatus"),
        "status": list("status", "edgeResponseStatus"),
        "countries": list("countries", "clientCountryName"),
        "hosts": list("hosts", "clientRequestHTTPHost"),
        "series": rows("series").iter().map(|r| json!({ "t": r["dimensions"]["datetimeMinute"], "requests": r["count"], "bytes": bytes(r) })).collect::<Vec<_>>(),
    })
}

async fn refresh_cloudflare(s: &AppState) {
    let Some((token, zone)) = cloudflare_config(s).await else { return };
    let until = chrono::Utc::now();
    let since = until - chrono::Duration::hours(1);
    let body = json!({ "query": CLOUDFLARE_QUERY, "variables": { "zone": zone, "since": since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true), "until": until.to_rfc3339_opts(chrono::SecondsFormat::Secs, true) } });
    let result = async {
        let response = s.http.post("https://api.cloudflare.com/client/v4/graphql").timeout(Duration::from_secs(20)).bearer_auth(token).json(&body).send().await?;
        let data: Value = response.json().await?;
        if let Some(message) = data["errors"].as_array().and_then(|e| e.first()).and_then(|e| e["message"].as_str()) {
            anyhow::bail!("{message}");
        }
        Ok::<_, anyhow::Error>(summarize_cloudflare(&data))
    }
    .await;
    let mut ops = ops().lock().unwrap();
    ops.cloudflare_at = crate::routes::now();
    match result {
        Ok(summary) => {
            ops.cloudflare = summary;
            ops.cloudflare_error.clear();
        }
        Err(error) => ops.cloudflare_error = error.to_string().chars().take(200).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_background_worker_is_not_an_alarm() {
        let busy = |service: &str| {
            let mut c = json!({"id": format!("id-{service}"), "short": service, "state": "running", "health": "", "restarts": 0, "oomKilled": false, "cpu": 50.0, "cpuLimit": 0.5, "mem": 1, "memLimit": 1000.0});
            c["name"] = json!(service);
            c
        };
        let mut ops = Ops::default();
        let mut fired = Vec::new();
        for tick in 0..BATCH_HOT_SAMPLES {
            for (key, severity, ..) in alerts(&mut ops, &[busy("covers"), busy("api")], &[], i64::from(tick) * 5000) {
                fired.push((key, severity, tick));
            }
        }
        assert_eq!(fired.iter().filter(|f| f.0 == "container-cpu:id-api").count(), 1, "the API warns after five minutes");
        assert!(fired.iter().any(|f| f.0 == "container-cpu:id-api" && f.1 == "warning" && f.2 == HOT_SAMPLES - 1));
        let covers: Vec<_> = fired.iter().filter(|f| f.0 == "container-cpu:id-covers").collect();
        assert_eq!(covers.len(), 1, "a worker only after an hour: {fired:?}");
        assert_eq!((covers[0].1, covers[0].2), ("info", BATCH_HOT_SAMPLES - 1));
    }

    fn container(id: &str, service: &str, state: &str, restarts: i64) -> Value {
        json!({"id": id, "name": format!("samplevault-owner-{service}-1"), "project": "samplevault-owner", "service": service, "state": state, "health": "", "restarts": restarts, "oomKilled": false, "cpu": 10.0, "mem": 100, "netRx": 1000, "netTx": 2000, "at": 0})
    }

    #[test]
    fn a_container_that_stops_by_itself_raises_an_alert_but_an_owner_action_does_not() {
        let mut ops = Ops::default();
        let mut last = HashMap::new();
        let first = with_rates(&json!({"at": 1000, "containers": [container("aaaaaaaaaaaa", "api", "running", 0), container("bbbbbbbbbbbb", "covers", "running", 0)]}), &mut last);
        assert!(alerts(&mut ops, &first, &[], 1000).is_empty());
        ops.expected.insert("bbbbbbbbbbbb".into(), 1500);
        let second = with_rates(&json!({"at": 6000, "containers": [container("aaaaaaaaaaaa", "api", "exited", 1), container("bbbbbbbbbbbb", "covers", "exited", 0)]}), &mut last);
        let raised = alerts(&mut ops, &second, &[], 6000);
        let keys: Vec<&str> = raised.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(keys, ["container-down:aaaaaaaaaaaa", "container-restart:aaaaaaaaaaaa"]);
        assert_eq!(second[0]["short"], "api");
        assert_eq!(second[0]["critical"], true);
    }

    #[test]
    fn network_rates_are_per_second() {
        let mut last = HashMap::new();
        with_rates(&json!({"at": 1000, "containers": [{"id": "aaaaaaaaaaaa", "netRx": 1000, "netTx": 0}]}), &mut last);
        let now = with_rates(&json!({"at": 3000, "containers": [{"id": "aaaaaaaaaaaa", "netRx": 5000, "netTx": 2000}]}), &mut last);
        assert_eq!((now[0]["rxRate"].as_f64(), now[0]["txRate"].as_f64()), (Some(2000.0), Some(1000.0)));
    }

    #[test]
    fn cloudflare_answers_are_reduced() {
        let data = json!({"data": {"viewer": {"zones": [{
            "totals": [{"count": 100, "sum": {"edgeResponseBytes": 5000}}],
            "cache": [{"count": 80, "dimensions": {"cacheStatus": "hit"}, "sum": {"edgeResponseBytes": 4000}}, {"count": 20, "dimensions": {"cacheStatus": "miss"}, "sum": {"edgeResponseBytes": 1000}}],
            "status": [{"count": 95, "dimensions": {"edgeResponseStatus": 200}}, {"count": 5, "dimensions": {"edgeResponseStatus": 502}}],
            "countries": [], "hosts": [], "series": []
        }]}}});
        let s = summarize_cloudflare(&data);
        assert_eq!((s["requests"].as_f64(), s["cacheHit"].as_f64(), s["errors5xx"].as_f64()), (Some(100.0), Some(0.8), Some(5.0)));
        assert!(valid_zone(&"a".repeat(32)) && !valid_zone("nope"));
        assert!(valid_token(&"t-_".repeat(12)) && !valid_token("short"));
    }
}
