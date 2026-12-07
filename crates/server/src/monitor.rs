//! Service monitoring for Admin Web, without a shell or Docker socket:
//!
//! * every long-running mode writes a heartbeat row every 10 s;
//! * the API measures its own request latency and error rate;
//! * the API reads host CPU, memory, disk and network from `/proc` (Linux only;
//!   elsewhere host metrics are reported as unavailable, never guessed);
//! * a monitor loop in the API turns heartbeat age into service status, emits
//!   `service.health.changed` / `job.failed` events and publishes live
//!   `metrics.updated` / `job.stats` while someone is watching.
//!
//! A service is Operational only with a fresh heartbeat. Stale data is Unknown,
//! long silence is Offline; nothing is reported healthy without evidence.
use crate::{
    admin_events,
    error::ApiResult,
    rbac::{perm, Perm, Staff},
    routes::now,
    AppState,
};
use axum::{
    body::Body,
    extract::State,
    http::Request,
    middleware::Next,
    response::Response,
    Json,
};
use serde_json::{json, Value};
use sqlx::Row;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(10);
/// Older than this, a heartbeat proves nothing: Unknown.
pub const STALE_MS: i64 = 30_000;
/// Older than this, the service is treated as down: Offline.
pub const OFFLINE_MS: i64 = 120_000;

// ------------------------------------------------------------ heartbeats

/// Spawn the heartbeat loop for one service mode.
pub fn heartbeat(s: AppState, service: &'static str) {
    let started = now();
    let instance = std::env::var("HOSTNAME").unwrap_or_default().chars().take(64).collect::<String>();
    let sha = std::env::var("R9_GIT_SHA").unwrap_or_default().chars().take(40).collect::<String>();
    tokio::spawn(async move {
        loop {
            let detail = json!({"pid": std::process::id()});
            let result = sqlx::query("INSERT INTO service_heartbeats(service,instance,git_sha,started_at,last_beat,detail) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(service) DO UPDATE SET instance=excluded.instance,git_sha=excluded.git_sha,started_at=excluded.started_at,last_beat=excluded.last_beat,detail=excluded.detail")
                .bind(service)
                .bind(&instance)
                .bind(&sha)
                .bind(started)
                .bind(now())
                .bind(detail.to_string())
                .execute(&s.db)
                .await;
            if let Err(error) = result {
                tracing::warn!(%error, service, "heartbeat not written");
            }
            tokio::time::sleep(HEARTBEAT_EVERY).await;
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    Operational,
    Degraded,
    Offline,
    Unknown,
    Maintenance,
}
impl Health {
    pub fn as_str(self) -> &'static str {
        match self {
            Health::Operational => "operational",
            Health::Degraded => "degraded",
            Health::Offline => "offline",
            Health::Unknown => "unknown",
            Health::Maintenance => "maintenance",
        }
    }
}

pub fn heartbeat_health(age_ms: Option<i64>) -> Health {
    match age_ms {
        None => Health::Unknown,
        Some(age) if age <= STALE_MS => Health::Operational,
        Some(age) if age <= OFFLINE_MS => Health::Unknown,
        Some(_) => Health::Offline,
    }
}

/// Services Admin Web expects to hear from (`ADMIN_EXPECTED_SERVICES`, comma separated).
fn expected_services() -> Vec<String> {
    std::env::var("ADMIN_EXPECTED_SERVICES")
        .unwrap_or_else(|_| "api".into())
        .split(',')
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .collect()
}

async fn services(s: &AppState) -> ApiResult<Vec<Value>> {
    let at = now();
    let rows = sqlx::query("SELECT service,instance,git_sha,started_at,last_beat FROM service_heartbeats ORDER BY service")
        .fetch_all(&s.db)
        .await?;
    let mut seen = HashMap::new();
    for row in rows {
        let name: String = row.try_get("service")?;
        let last: i64 = row.try_get("last_beat")?;
        seen.insert(name.clone(), json!({
            "name": name,
            "status": heartbeat_health(Some(at - last)).as_str(),
            "lastBeat": last,
            "ageMs": at - last,
            "startedAt": row.try_get::<i64, _>("started_at")?,
            "instance": row.try_get::<String, _>("instance")?,
            "gitSha": row.try_get::<String, _>("git_sha")?,
        }));
    }
    let mut list: Vec<Value> = Vec::new();
    for name in expected_services() {
        list.push(seen.remove(&name).unwrap_or_else(|| json!({"name": name, "status": "unknown", "lastBeat": Value::Null, "ageMs": Value::Null, "note": "No heartbeat received yet"})));
    }
    let mut rest: Vec<_> = seen.into_values().collect();
    rest.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    list.extend(rest);
    Ok(list)
}

// ------------------------------------------------------------ request metrics

#[derive(Default)]
struct Window {
    minute: i64,
    requests: u64,
    errors: u64,
    durations: Vec<u32>,
}

#[derive(Default)]
pub struct RequestStats {
    current: Mutex<Window>,
    /// Finished minutes not yet written to metrics_minutely, plus the last few for live views.
    done: Mutex<Vec<(i64, u64, u64, u32, u32)>>,
}

fn percentile(sorted: &[u32], p: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

impl RequestStats {
    pub fn record(&self, millis: u32, error: bool) {
        let minute = now() / 60_000;
        let mut window = self.current.lock().unwrap();
        if window.minute != minute {
            if window.requests > 0 {
                let mut sorted = std::mem::take(&mut window.durations);
                sorted.sort_unstable();
                let entry = (window.minute, window.requests, window.errors, percentile(&sorted, 0.5), percentile(&sorted, 0.95));
                let mut done = self.done.lock().unwrap();
                done.push(entry);
                let excess = done.len().saturating_sub(120);
                done.drain(..excess);
            }
            *window = Window { minute, ..Default::default() };
        }
        window.requests += 1;
        if error {
            window.errors += 1;
        }
        if window.durations.len() < 8192 {
            window.durations.push(millis);
        }
    }
    /// Live view over the current minute plus the last four finished ones.
    pub fn summary(&self) -> Value {
        let minute = now() / 60_000;
        let (requests, errors, mut durations) = {
            let window = self.current.lock().unwrap();
            if window.minute == minute { (window.requests, window.errors, window.durations.clone()) } else { (0, 0, Vec::new()) }
        };
        durations.sort_unstable();
        let done = self.done.lock().unwrap();
        let recent: Vec<_> = done.iter().filter(|(m, ..)| *m >= minute - 4).collect();
        let total: u64 = requests + recent.iter().map(|r| r.1).sum::<u64>();
        let failed: u64 = errors + recent.iter().map(|r| r.2).sum::<u64>();
        let minutes = 1 + recent.len() as u64;
        let p95_recent = recent.iter().map(|r| r.4).max().unwrap_or(0);
        json!({
            "windowMinutes": minutes,
            "requestsPerMinute": total / minutes,
            "errorRate": if total == 0 { Value::Null } else { json!((failed as f64) / (total as f64)) },
            "p50Ms": if durations.is_empty() { Value::Null } else { json!(percentile(&durations, 0.5)) },
            "p95Ms": if durations.is_empty() && p95_recent == 0 { Value::Null } else { json!(percentile(&durations, 0.95).max(p95_recent)) },
        })
    }
    fn take_finished(&self) -> Vec<(i64, u64, u64, u32, u32)> {
        let done = self.done.lock().unwrap();
        done.clone()
    }
}

/// Axum middleware: time every API request. SSE streams count once, at open.
pub async fn track(State(stats): State<Arc<RequestStats>>, request: Request<Body>, next: Next) -> Response {
    let started = Instant::now();
    let response = next.run(request).await;
    let millis = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
    stats.record(millis, response.status().is_server_error());
    response
}

// ------------------------------------------------------------ host metrics

#[derive(Default)]
pub struct HostSampler {
    previous: Mutex<Option<(Instant, u64, u64, u64, u64)>>,
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn cpu_jiffies() -> Option<(u64, u64)> {
    let stat = read("/proc/stat")?;
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    let values: Vec<u64> = line.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    if values.len() < 4 {
        return None;
    }
    let idle = values[3] + values.get(4).copied().unwrap_or(0);
    Some((values.iter().sum(), idle))
}

fn net_bytes() -> Option<(u64, u64)> {
    let dev = read("/proc/net/dev")?;
    let (mut rx, mut tx) = (0u64, 0u64);
    for line in dev.lines().skip(2) {
        let (name, rest) = line.split_once(':')?;
        if name.trim() == "lo" {
            continue;
        }
        let values: Vec<u64> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        if values.len() >= 9 {
            rx += values[0];
            tx += values[8];
        }
    }
    Some((rx, tx))
}

fn meminfo() -> Option<(u64, u64)> {
    let info = read("/proc/meminfo")?;
    let field = |key: &str| -> Option<u64> {
        info.lines()
            .find(|l| l.starts_with(key))?
            .split_whitespace()
            .nth(1)?
            .parse::<u64>()
            .ok()
            .map(|kb| kb * 1024)
    };
    let total = field("MemTotal:")?;
    let available = field("MemAvailable:")?;
    Some((total, total.saturating_sub(available)))
}

#[cfg(unix)]
fn disk(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a valid NUL-terminated string and `stat` is a writable struct.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block = stat.f_frsize as u64;
    let total = stat.f_blocks as u64 * block;
    let free = stat.f_bavail as u64 * block;
    Some((total, total.saturating_sub(free)))
}
#[cfg(not(unix))]
fn disk(_: &std::path::Path) -> Option<(u64, u64)> {
    None
}

impl HostSampler {
    /// `None` where `/proc` is unavailable (development on macOS).
    pub fn sample(&self, data_dir: &std::path::Path) -> Option<Value> {
        let (cpu_total, cpu_idle) = cpu_jiffies()?;
        let (rx, tx) = net_bytes().unwrap_or((0, 0));
        let mut previous = self.previous.lock().unwrap();
        let now_instant = Instant::now();
        let (cpu, rx_rate, tx_rate) = match *previous {
            Some((at, total, idle, prx, ptx)) if cpu_total > total => {
                let seconds = now_instant.duration_since(at).as_secs_f64().max(0.001);
                let busy = 1.0 - (cpu_idle.saturating_sub(idle) as f64 / (cpu_total - total) as f64);
                (
                    json!((busy * 1000.0).round() / 10.0),
                    json!((rx.saturating_sub(prx) as f64 / seconds).round()),
                    json!((tx.saturating_sub(ptx) as f64 / seconds).round()),
                )
            }
            _ => (Value::Null, Value::Null, Value::Null),
        };
        *previous = Some((now_instant, cpu_total, cpu_idle, rx, tx));
        let memory = meminfo().map(|(total, used)| json!({"totalBytes": total, "usedBytes": used}));
        let disk = disk(data_dir).map(|(total, used)| json!({"totalBytes": total, "usedBytes": used, "path": "data"}));
        let uptime = read("/proc/uptime")
            .and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok())
            .map(|v| v as u64);
        let load = read("/proc/loadavg").map(|v| v.split_whitespace().take(3).filter_map(|x| x.parse::<f64>().ok()).collect::<Vec<_>>());
        let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        Some(json!({
            "cpuPercent": cpu,
            "cpus": cpus,
            "load": load,
            "memory": memory,
            "disk": disk,
            "network": {"rxBytesPerSec": rx_rate, "txBytesPerSec": tx_rate},
            "uptimeSec": uptime,
            "sampledAt": now(),
        }))
    }
}

// ------------------------------------------------------------ checks

async fn database_check(s: &AppState) -> Value {
    let started = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(3), sqlx::query("SELECT 1").execute(&s.db)).await;
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(Ok(_)) => json!({"name":"database","status": if ms > 1000 {"degraded"} else {"operational"},"latencyMs": ms}),
        _ => json!({"name":"database","status":"offline","latencyMs": Value::Null}),
    }
}

/// The media listener's own /health, over the internal network only.
async fn media_check(s: &AppState) -> Value {
    let Some(base) = std::env::var("MEDIA_INTERNAL_URL").ok().filter(|v| !v.is_empty()) else {
        return json!({"name":"media","status":"unknown","latencyMs": Value::Null,"note":"MEDIA_INTERNAL_URL not set"});
    };
    let started = Instant::now();
    let result = s
        .http
        .get(format!("{}/health", base.trim_end_matches('/')))
        .timeout(Duration::from_secs(3))
        .send()
        .await;
    let ms = started.elapsed().as_millis() as u64;
    match result {
        Ok(response) if response.status().is_success() => json!({"name":"media","status": if ms > 1500 {"degraded"} else {"operational"},"latencyMs": ms}),
        Ok(_) => json!({"name":"media","status":"degraded","latencyMs": ms}),
        Err(_) => json!({"name":"media","status":"offline","latencyMs": Value::Null}),
    }
}

pub async fn maintenance(s: &AppState) -> bool {
    sqlx::query_scalar::<_, String>("SELECT value FROM app_settings WHERE key='maintenance'")
        .fetch_optional(&s.db)
        .await
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str::<Value>(&v).ok())
        .is_some_and(|v| v["enabled"].as_bool() == Some(true))
}

fn overall(statuses: &[&str], maintenance: bool) -> Health {
    if maintenance {
        return Health::Maintenance;
    }
    if statuses.is_empty() {
        return Health::Unknown;
    }
    if statuses.contains(&"offline") || statuses.contains(&"degraded") {
        return Health::Degraded;
    }
    if statuses.contains(&"unknown") {
        return Health::Unknown;
    }
    Health::Operational
}

pub async fn snapshot(s: &AppState) -> ApiResult<Value> {
    let (database, media) = tokio::join!(database_check(s), media_check(s));
    let services = services(s).await?;
    let maintenance = maintenance(s).await;
    let mut statuses: Vec<&str> = services.iter().filter_map(|v| v["status"].as_str()).collect();
    statuses.push(database["status"].as_str().unwrap_or("unknown"));
    if media["status"] != "unknown" || std::env::var("MEDIA_INTERNAL_URL").is_ok_and(|v| !v.is_empty()) {
        statuses.push(media["status"].as_str().unwrap_or("unknown"));
    }
    let status = overall(&statuses, maintenance);
    Ok(json!({
        "status": status.as_str(),
        "maintenance": maintenance,
        "host": s.host.sample(&s.config.cloud_data_dir),
        "checks": [database, media],
        "services": services,
        "api": s.request_stats.summary(),
        "checkedAt": now(),
        "thresholds": {"staleMs": STALE_MS, "offlineMs": OFFLINE_MS},
    }))
}

/// `GET /v1/admin/system`: server, service and API health.
pub async fn system(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    Ok(Json(snapshot(&s).await?))
}

/// `GET /v1/admin/metrics/history?minutes=`: request rollups.
pub async fn history(
    State(s): State<AppState>,
    _: Staff<perm::Read>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> ApiResult<Json<Value>> {
    let minutes = q.get("minutes").and_then(|v| v.parse::<i64>().ok()).unwrap_or(60).clamp(5, 60 * 24 * 7);
    let from = now() / 60_000 - minutes;
    let rows = sqlx::query("SELECT minute,requests,errors,p50_ms,p95_ms FROM metrics_minutely WHERE minute>=$1 ORDER BY minute")
        .bind(from)
        .fetch_all(&s.db)
        .await?;
    let points = rows
        .iter()
        .map(|r| -> ApiResult<Value> {
            Ok(json!({"at": r.try_get::<i64, _>("minute")? * 60_000, "requests": r.try_get::<i64, _>("requests")?, "errors": r.try_get::<i64, _>("errors")?, "p50Ms": r.try_get::<i64, _>("p50_ms")?, "p95Ms": r.try_get::<i64, _>("p95_ms")?}))
        })
        .collect::<ApiResult<Vec<_>>>()?;
    Ok(Json(json!({"points": points})))
}

// ------------------------------------------------------------ monitor loop

/// Cheap fingerprints of data that changes without an audited admin action
/// (imports, workers, sign-ups, plays and downloads). When one moves, open
/// Admin pages refetch just that area instead of polling everything.
async fn change_fingerprints(s: &AppState) -> ApiResult<HashMap<&'static str, String>> {
    let mut out = HashMap::new();
    for (area, sql) in [
        ("catalog", "SELECT CAST(count(*) AS TEXT) || ':' || CAST(COALESCE(max(created_at),0) AS TEXT) FROM samples"),
        ("packs", "SELECT CAST(count(*) AS TEXT) || ':' || COALESCE(max(genre),'') FROM packs"),
        ("metadata", "SELECT CAST(count(*) AS TEXT) || ':' || CAST(COALESCE(max(updated_at),0) AS TEXT) FROM metadata_overrides"),
        ("users", "SELECT CAST(count(*) AS TEXT) || ':' || CAST(COALESCE(max(created_at),0) AS TEXT) FROM users"),
        ("usage", "SELECT CAST(COALESCE(max(created_at),0) AS TEXT) FROM usage_events"),
        ("uploads", "SELECT CAST(count(*) AS TEXT) FROM uploads"),
    ] {
        let value: Option<String> = sqlx::query_scalar(sql).fetch_one(&s.db).await?;
        out.insert(area, value.unwrap_or_default());
    }
    Ok(out)
}

async fn job_counts(s: &AppState) -> ApiResult<HashMap<(String, String), i64>> {
    let rows = sqlx::query("SELECT kind,state,count(*) AS n FROM source_jobs GROUP BY kind,state")
        .fetch_all(&s.db)
        .await?;
    let mut map = HashMap::new();
    for row in rows {
        map.insert((row.try_get("kind")?, row.try_get("state")?), row.try_get::<i64, _>("n")?);
    }
    Ok(map)
}

fn stats_json(counts: &HashMap<(String, String), i64>) -> Value {
    let mut kinds: HashMap<&str, serde_json::Map<String, Value>> = HashMap::new();
    for ((kind, state), n) in counts {
        kinds.entry(kind.as_str()).or_default().insert(state.clone(), json!(n));
    }
    let mut list: Vec<Value> = kinds.into_iter().map(|(k, v)| json!({"kind": k, "states": v})).collect();
    list.sort_by(|a, b| a["kind"].as_str().cmp(&b["kind"].as_str()));
    json!({"kinds": list, "at": now()})
}

async fn rollup(s: &AppState, written: &mut i64) {
    for (minute, requests, errors, p50, p95) in s.request_stats.take_finished() {
        if minute <= *written {
            continue;
        }
        let result = sqlx::query("INSERT INTO metrics_minutely(minute,requests,errors,p50_ms,p95_ms) VALUES($1,$2,$3,$4,$5) ON CONFLICT(minute) DO UPDATE SET requests=excluded.requests,errors=excluded.errors,p50_ms=excluded.p50_ms,p95_ms=excluded.p95_ms")
            .bind(minute)
            .bind(requests as i64)
            .bind(errors as i64)
            .bind(p50 as i64)
            .bind(p95 as i64)
            .execute(&s.db)
            .await;
        if result.is_ok() {
            *written = minute;
        }
    }
}

/// Runs inside the API process only.
pub fn start(s: AppState) {
    tokio::spawn(async move {
        let mut tick: u64 = 0;
        let mut last_health: HashMap<String, String> = HashMap::new();
        let mut last_jobs: Option<HashMap<(String, String), i64>> = None;
        let mut written_minute = 0i64;
        let mut last_fingerprints: Option<HashMap<&'static str, String>> = None;
        // Only failures reported after this process started raise notifications.
        let mut backups_seen = now();
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            tick += 1;
            let watching = s.events.listeners() > 0;
            // Live host/API metrics every 3 s while someone is watching.
            if watching && tick % 3 == 0 {
                s.events.publish_ephemeral(
                    "metrics.updated",
                    Perm::Read,
                    json!({"host": s.host.sample(&s.config.cloud_data_dir), "api": s.request_stats.summary()}),
                );
            }
            // Queue statistics: every 2 s while watched, every 10 s otherwise (failure detection).
            if tick % (if watching { 2 } else { 10 }) == 0 {
                if let Ok(counts) = job_counts(&s).await {
                    if last_jobs.as_ref() != Some(&counts) {
                        if let Some(previous) = &last_jobs {
                            for ((kind, state), n) in &counts {
                                let before = previous.get(&(kind.clone(), state.clone())).copied().unwrap_or(0);
                                if state == "failed" && *n > before {
                                    let _ = admin_events::emit_now(&s, "job.failed", "job_kind", kind, Perm::Read,
                                        json!({"kind": kind, "newlyFailed": n - before, "failed": n})).await;
                                    crate::admin_modules::rule_job_failed(&s, kind, n - before, *n).await;
                                }
                                if state == "complete" && *n > before {
                                    let _ = admin_events::emit_now(&s, "job.completed", "job_kind", kind, Perm::Read,
                                        json!({"kind": kind, "newlyCompleted": n - before, "complete": n})).await;
                                }
                            }
                        }
                        s.events.publish_ephemeral("job.stats", Perm::Read, stats_json(&counts));
                        last_jobs = Some(counts);
                    }
                }
            }
            // Data changed by workers or customers: every 5 s while someone is watching.
            if watching && tick % 5 == 0 {
                match change_fingerprints(&s).await {
                    Ok(now_prints) => {
                        if let Some(before) = &last_fingerprints {
                            let mut areas: Vec<&str> = now_prints
                                .iter()
                                .filter(|(area, value)| before.get(*area) != Some(*value))
                                .map(|(area, _)| *area)
                                .collect();
                            areas.sort_unstable();
                            if !areas.is_empty() {
                                s.events.publish_ephemeral("data.changed", Perm::Read, json!({ "areas": areas }));
                            }
                        }
                        last_fingerprints = Some(now_prints);
                    }
                    Err(error) => tracing::debug!(?error, "Change check skipped"),
                }
            } else if !watching {
                last_fingerprints = None;
            }
            // Service health transitions every 5 s.
            if tick % 5 == 0 {
                if let Ok(list) = services(&s).await {
                    let first = last_health.is_empty();
                    for service in list {
                        let name = service["name"].as_str().unwrap_or_default().to_owned();
                        let status = service["status"].as_str().unwrap_or("unknown").to_owned();
                        let before = last_health.insert(name.clone(), status.clone());
                        if !first && before.as_deref() != Some(status.as_str()) {
                            let _ = admin_events::emit_now(&s, "service.health.changed", "service", &name, Perm::Read,
                                json!({"service": name, "from": before, "to": status})).await;
                            crate::admin_modules::rule_service(&s, &name, &status).await;
                        }
                    }
                }
            }
            if tick % 60 == 0 {
                rollup(&s, &mut written_minute).await;
                crate::admin_modules::rule_backups(&s, &mut backups_seen).await;
            }
            if tick % 900 == 0 {
                crate::admin_modules::rule_storage(&s).await;
            }
            if tick % 3600 == 0 {
                let _ = admin_events::prune(&s).await;
                let _ = sqlx::query("DELETE FROM metrics_minutely WHERE minute<$1").bind(now() / 60_000 - 30 * 24 * 60).execute(&s.db).await;
                let _ = sqlx::query("DELETE FROM auth_events WHERE created_at<$1").bind(now() - 180 * 24 * 60 * 60 * 1000).execute(&s.db).await;
            }
        }
    });
}

#[cfg(test)]
mod tests {

    #[tokio::test]
    async fn a_new_sign_up_changes_only_the_users_fingerprint() {
        let (_dir, s) = crate::security_tests::setup().await;
        let before = change_fingerprints(&s).await.unwrap();
        sqlx::query("INSERT INTO users(id,email,status,created_at) VALUES('new-user','n@example.invalid','active',99)")
            .execute(&s.db).await.unwrap();
        let after = change_fingerprints(&s).await.unwrap();
        let changed: Vec<&str> = after.iter().filter(|(k, v)| before.get(*k) != Some(*v)).map(|(k, _)| *k).collect();
        assert_eq!(changed, ["users"]);
    }

    use super::*;

    #[test]
    fn heartbeat_age_never_reads_as_healthy_without_fresh_data() {
        assert_eq!(heartbeat_health(None), Health::Unknown);
        assert_eq!(heartbeat_health(Some(1_000)), Health::Operational);
        assert_eq!(heartbeat_health(Some(STALE_MS + 1)), Health::Unknown);
        assert_eq!(heartbeat_health(Some(OFFLINE_MS + 1)), Health::Offline);
        assert_eq!(overall(&[], false), Health::Unknown);
        assert_eq!(overall(&["operational", "unknown"], false), Health::Unknown);
        assert_eq!(overall(&["operational", "offline"], false), Health::Degraded);
        assert_eq!(overall(&["operational"], true), Health::Maintenance);
        assert_eq!(overall(&["operational", "operational"], false), Health::Operational);
    }

    #[test]
    fn request_stats_report_rates_and_percentiles() {
        let stats = RequestStats::default();
        for ms in 1..=100 {
            stats.record(ms, ms > 95);
        }
        let summary = stats.summary();
        assert_eq!(summary["requestsPerMinute"], 100);
        assert_eq!(summary["errorRate"], 0.05);
        assert_eq!(summary["p50Ms"], 51);
        assert_eq!(summary["p95Ms"], 95);
        assert_eq!(RequestStats::default().summary()["errorRate"], Value::Null);
    }
}
