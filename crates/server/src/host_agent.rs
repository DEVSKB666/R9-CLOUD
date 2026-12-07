//! The host agent: the only R9 CLOUD process that can reach the Docker socket.
//!
//! It runs as its own container (`samplevault-server --host-agent`) with no
//! network, no capabilities and a read-only filesystem. The Core API reaches it
//! through a unix socket in a volume that only the two of them mount, and signs
//! every request with a key the agent writes into that volume.
//!
//! What it can do is fixed here and nowhere else:
//! - report containers (name, image, state, health, restarts, CPU, memory,
//!   network, disk), host services from cgroups, and image/volume totals;
//! - start, stop or restart one container by id.
//!
//! There is no exec, no logs, no inspect passthrough, no environment, no labels
//! beyond the compose project/service, and no way to run a command.
use anyhow::{anyhow, bail, Context, Result};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

/// Requests older (or newer) than this are refused.
const MAX_SKEW_MS: i64 = 30_000;
const DOCKER_API: &str = "/v1.47";
pub const ACTIONS: &[&str] = &["start", "stop", "restart"];

pub fn agent_dir() -> PathBuf {
    std::env::var_os("R9_AGENT_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/run/r9-agent"))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// `hex(HMAC-SHA256(key, "METHOD\nPATH\nTIME\nNONCE"))`.
pub fn sign(key: &[u8], method: &str, path: &str, time: i64, nonce: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    mac.update(format!("{method}\n{path}\n{time}\n{nonce}").as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Constant-time check of a signature and its age.
pub fn verify(key: &[u8], method: &str, path: &str, time: i64, nonce: &str, signature: &str, now: i64) -> bool {
    if (now - time).abs() > MAX_SKEW_MS || nonce.len() < 16 || nonce.len() > 64 {
        return false;
    }
    let Ok(given) = hex::decode(signature) else { return false };
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    mac.update(format!("{method}\n{path}\n{time}\n{nonce}").as_bytes());
    mac.verify_slice(&given).is_ok()
}

/// One HTTP/1.1 request over a unix socket, with a size cap and a timeout.
#[cfg(unix)]
pub async fn unix_request(socket: &Path, method: &str, path: &str, headers: &[(&str, String)], max: usize, timeout: Duration) -> Result<(u16, Vec<u8>)> {
    use http_body_util::BodyExt;
    let work = async {
        let stream = tokio::net::UnixStream::connect(socket).await.with_context(|| format!("connect {}", socket.display()))?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(hyper_util::rt::TokioIo::new(stream)).await?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut request = hyper::Request::builder().method(method).uri(path).header("host", "localhost");
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let response = sender.send_request(request.body(http_body_util::Empty::<bytes::Bytes>::new())?).await?;
        let status = response.status().as_u16();
        let body = http_body_util::Limited::new(response.into_body(), max).collect().await.map_err(|e| anyhow!("{e}"))?.to_bytes();
        Ok::<_, anyhow::Error>((status, body.to_vec()))
    };
    tokio::time::timeout(timeout, work).await.map_err(|_| anyhow!("timed out"))?
}

#[cfg(not(unix))]
pub async fn unix_request(_: &Path, _: &str, _: &str, _: &[(&str, String)], _: usize, _: Duration) -> Result<(u16, Vec<u8>)> {
    bail!("The host agent needs a unix host")
}

// --------------------------------------------------------------- docker side

struct Docker {
    socket: PathBuf,
}

impl Docker {
    async fn get(&self, path: &str) -> Result<Value> {
        let (status, body) = unix_request(&self.socket, "GET", &format!("{DOCKER_API}{path}"), &[], 16 * 1024 * 1024, Duration::from_secs(20)).await?;
        if !(200..300).contains(&status) {
            bail!("docker answered {status}");
        }
        Ok(serde_json::from_slice(&body)?)
    }
    async fn post(&self, path: &str) -> Result<u16> {
        let (status, _) = unix_request(&self.socket, "POST", &format!("{DOCKER_API}{path}"), &[], 64 * 1024, Duration::from_secs(60)).await?;
        Ok(status)
    }
}

/// CPU nanoseconds used so far, and when they were read.
#[derive(Default, Clone, Copy)]
struct CpuMark {
    used: u64,
    at: i64,
}

fn cpu_percent(before: Option<CpuMark>, now: CpuMark) -> f64 {
    match before {
        Some(b) if now.at > b.at && now.used >= b.used => (now.used - b.used) as f64 / ((now.at - b.at) as f64 * 1_000_000.0) * 100.0,
        _ => 0.0,
    }
}

fn millis(rfc3339: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(rfc3339).ok().map(|t| t.timestamp_millis()).filter(|t| *t > 0)
}

/// The fields of one container the Core API may see. Nothing else is copied.
pub(crate) fn container_view(listed: &Value, inspected: &Value, stats: &Value, cpu: f64, sizes: &HashMap<String, (i64, i64)>) -> Value {
    let id: String = listed["Id"].as_str().unwrap_or_default().chars().take(12).collect();
    let name = listed["Names"][0].as_str().unwrap_or_default().trim_start_matches('/').to_owned();
    let labels = &listed["Labels"];
    let memory = &stats["memory_stats"];
    let inactive = memory["stats"]["inactive_file"].as_u64().unwrap_or(0);
    let used = memory["usage"].as_u64().unwrap_or(0).saturating_sub(inactive);
    let (mut rx, mut tx) = (0u64, 0u64);
    if let Some(networks) = stats["networks"].as_object() {
        for n in networks.values() {
            rx += n["rx_bytes"].as_u64().unwrap_or(0);
            tx += n["tx_bytes"].as_u64().unwrap_or(0);
        }
    }
    let (mut read, mut write) = (0u64, 0u64);
    for io in stats["blkio_stats"]["io_service_bytes_recursive"].as_array().map(Vec::as_slice).unwrap_or_default() {
        match io["op"].as_str().map(str::to_lowercase).as_deref() {
            Some("read") => read += io["value"].as_u64().unwrap_or(0),
            Some("write") => write += io["value"].as_u64().unwrap_or(0),
            _ => {}
        }
    }
    let host = &inspected["HostConfig"];
    let state = &inspected["State"];
    let (size, image_size) = sizes.get(&id).copied().unwrap_or((0, 0));
    json!({
        "id": id,
        "name": name,
        "project": labels["com.docker.compose.project"].as_str().unwrap_or(""),
        "service": labels["com.docker.compose.service"].as_str().unwrap_or(""),
        "image": listed["Image"].as_str().unwrap_or(""),
        "state": listed["State"].as_str().unwrap_or(""),
        "status": listed["Status"].as_str().unwrap_or(""),
        "health": state["Health"]["Status"].as_str().unwrap_or(""),
        "oomKilled": state["OOMKilled"].as_bool().unwrap_or(false),
        "exitCode": state["ExitCode"].as_i64().unwrap_or(0),
        "startedAt": state["StartedAt"].as_str().and_then(millis),
        "restarts": inspected["RestartCount"].as_i64().unwrap_or(0),
        "restartPolicy": host["RestartPolicy"]["Name"].as_str().unwrap_or(""),
        "networkMode": host["NetworkMode"].as_str().unwrap_or(""),
        "cpu": (cpu * 10.0).round() / 10.0,
        "cpuLimit": host["NanoCpus"].as_f64().map(|n| n / 1e9).filter(|n| *n > 0.0),
        "mem": used,
        "memLimit": host["Memory"].as_u64().filter(|m| *m > 0),
        "netRx": rx,
        "netTx": tx,
        "blkRead": read,
        "blkWrite": write,
        "pids": stats["pids_stats"]["current"].as_u64().unwrap_or(0),
        "size": size,
        "imageSize": image_size,
    })
}

/// Long-running host services (systemd units) from cgroup v2, read-only.
fn host_services(root: &Path, previous: &mut HashMap<String, CpuMark>, at: i64) -> Vec<Value> {
    let Ok(dir) = std::fs::read_dir(root.join("system.slice")) else { return vec![] };
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap_or_default();
    let field = |text: &str, key: &str| text.lines().find_map(|l| l.strip_prefix(key).and_then(|v| v.trim().parse::<u64>().ok())).unwrap_or(0);
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let unit = entry.file_name().to_string_lossy().into_owned();
        let Some(name) = unit.strip_suffix(".service") else { continue };
        let path = entry.path();
        let current: u64 = read(path.join("memory.current")).trim().parse().unwrap_or(0);
        let file = field(&read(path.join("memory.stat")), "file ");
        let used = current.saturating_sub(file);
        let cpu = CpuMark { used: field(&read(path.join("cpu.stat")), "usage_usec ") * 1000, at };
        let percent = cpu_percent(previous.get(name).copied(), cpu);
        previous.insert(name.to_owned(), cpu);
        if used < 16 * 1024 * 1024 && percent < 1.0 {
            continue;
        }
        out.push(json!({
            "name": name,
            "mem": used,
            "cpu": (percent * 10.0).round() / 10.0,
            "oomKills": field(&read(path.join("memory.events")), "oom_kill "),
            "tasks": read(path.join("pids.current")).trim().parse::<u64>().unwrap_or(0),
        }));
    }
    out.sort_by_key(|s| std::cmp::Reverse(s["mem"].as_u64().unwrap_or(0)));
    out.truncate(24);
    out
}

struct Collector {
    docker: Docker,
    cgroup: PathBuf,
    cpu: HashMap<String, CpuMark>,
    services_cpu: HashMap<String, CpuMark>,
    sizes: HashMap<String, (i64, i64)>,
    totals: Value,
    sized_at: i64,
}

impl Collector {
    async fn sizes(&mut self, now: i64) {
        if now - self.sized_at < 300_000 {
            return;
        }
        self.sized_at = now;
        let images = self.docker.get("/images/json").await.unwrap_or(Value::Null);
        let image_size: HashMap<String, i64> = images.as_array().map(Vec::as_slice).unwrap_or_default().iter().map(|i| (i["Id"].as_str().unwrap_or("").to_owned(), i["Size"].as_i64().unwrap_or(0))).collect();
        if let Ok(listed) = self.docker.get("/containers/json?all=1&size=1").await {
            self.sizes = listed
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .map(|c| {
                    let id: String = c["Id"].as_str().unwrap_or("").chars().take(12).collect();
                    let image = image_size.get(c["ImageID"].as_str().unwrap_or("")).copied().unwrap_or(0);
                    (id, (c["SizeRw"].as_i64().unwrap_or(0), image))
                })
                .collect();
        }
        if let Ok(df) = self.docker.get("/system/df").await {
            let sum = |key: &str, field: &str| df[key].as_array().map(|a| a.iter().map(|v| v.pointer(field).and_then(Value::as_i64).unwrap_or(0).max(0)).sum::<i64>()).unwrap_or(0);
            let count = |key: &str| df[key].as_array().map(Vec::len).unwrap_or(0);
            self.totals = json!({
                "images": {"count": count("Images"), "bytes": sum("Images", "/Size")},
                "volumes": {"count": count("Volumes"), "bytes": sum("Volumes", "/UsageData/Size")},
                "buildCache": sum("BuildCache", "/Size"),
            });
        }
    }

    async fn snapshot(&mut self) -> Result<Value> {
        let at = now_ms();
        self.sizes(at).await;
        let listed = self.docker.get("/containers/json?all=1").await?;
        let listed = listed.as_array().cloned().unwrap_or_default();
        let mut containers = Vec::new();
        for c in &listed {
            let full = c["Id"].as_str().unwrap_or_default().to_owned();
            if full.len() < 12 || !full.chars().all(|ch| ch.is_ascii_hexdigit()) {
                continue;
            }
            let running = c["State"] == "running";
            let inspect_path = format!("/containers/{full}/json");
            let (inspected, stats) = tokio::join!(
                self.docker.get(&inspect_path),
                async {
                    if running {
                        self.docker.get(&format!("/containers/{full}/stats?stream=false&one-shot=true")).await
                    } else {
                        Ok(Value::Null)
                    }
                }
            );
            let inspected = inspected.unwrap_or(Value::Null);
            let stats = stats.unwrap_or(Value::Null);
            let used = stats["cpu_stats"]["cpu_usage"]["total_usage"].as_u64().unwrap_or(0);
            let mark = CpuMark { used, at };
            let percent = if running { cpu_percent(self.cpu.get(&full).copied(), mark) } else { 0.0 };
            self.cpu.insert(full.clone(), mark);
            containers.push(container_view(c, &inspected, &stats, percent, &self.sizes));
        }
        self.cpu.retain(|id, _| listed.iter().any(|c| c["Id"].as_str() == Some(id)));
        let services = host_services(&self.cgroup, &mut self.services_cpu, at);
        Ok(json!({ "at": at, "containers": containers, "services": services, "totals": self.totals, "self": own_id() }))
    }
}

/// This agent's own short container id (its hostname), so it never stops itself.
fn own_id() -> String {
    std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().chars().take(12).collect()
}

// --------------------------------------------------------------- agent server

#[cfg(unix)]
pub async fn run() -> Result<()> {
    use axum::{
        extract::{Path as UrlPath, State},
        http::{HeaderMap, StatusCode},
        routing::{get, post},
        Json, Router,
    };
    use std::sync::Arc;
    use tokio::sync::{Mutex, RwLock};

    struct Agent {
        key: Vec<u8>,
        snapshot: RwLock<Value>,
        seen: Mutex<HashMap<String, i64>>,
        docker: Docker,
    }

    async fn check(agent: &Agent, method: &str, path: &str, headers: &HeaderMap) -> Result<(), StatusCode> {
        let time = headers.get("x-r9-time").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok()).ok_or(StatusCode::UNAUTHORIZED)?;
        let signature = headers.get("x-r9-sign").and_then(|v| v.to_str().ok()).ok_or(StatusCode::UNAUTHORIZED)?;
        let nonce = headers.get("x-r9-nonce").and_then(|v| v.to_str().ok()).ok_or(StatusCode::UNAUTHORIZED)?;
        let now = now_ms();
        if !verify(&agent.key, method, path, time, nonce, signature, now) {
            return Err(StatusCode::UNAUTHORIZED);
        }
        // Each signed request works once.
        let mut seen = agent.seen.lock().await;
        seen.retain(|_, at| now - *at < 2 * MAX_SKEW_MS);
        if seen.insert(signature.to_owned(), now).is_some() {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(())
    }

    async fn snapshot(State(agent): State<Arc<Agent>>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check(&agent, "GET", "/snapshot", &headers).await?;
        Ok(Json(agent.snapshot.read().await.clone()))
    }

    async fn act(State(agent): State<Arc<Agent>>, UrlPath((id, action)): UrlPath<(String, String)>, headers: HeaderMap) -> Result<Json<Value>, StatusCode> {
        check(&agent, "POST", &format!("/containers/{id}/{action}"), &headers).await?;
        if !ACTIONS.contains(&action.as_str()) || id.len() != 12 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(StatusCode::BAD_REQUEST);
        }
        // Only a container the agent itself listed, and never itself for "stop".
        let known = agent.snapshot.read().await["containers"].as_array().is_some_and(|all| all.iter().any(|c| c["id"] == id.as_str()));
        if !known {
            return Err(StatusCode::NOT_FOUND);
        }
        if action == "stop" && id == own_id() {
            return Err(StatusCode::CONFLICT);
        }
        let query = if action == "start" { String::new() } else { "?t=20".into() };
        let status = agent.docker.post(&format!("/containers/{id}/{action}{query}")).await.map_err(|_| StatusCode::BAD_GATEWAY)?;
        // 304: already in that state.
        if !(200..300).contains(&status) && status != 304 {
            return Err(StatusCode::BAD_GATEWAY);
        }
        Ok(Json(json!({ "ok": true, "changed": status != 304 })))
    }

    let dir = agent_dir();
    std::fs::create_dir_all(&dir)?;
    let key_path = dir.join("key");
    let key = match std::fs::read_to_string(&key_path) {
        Ok(k) if k.trim().len() == 64 => k.trim().to_owned(),
        _ => {
            let k = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
            std::fs::write(&key_path, &k)?;
            k
        }
    };
    {
        use std::os::unix::fs::PermissionsExt;
        // Readable by the API's user; the volume is mounted by the API and this agent only.
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o644))?;
    }
    let docker_socket = std::env::var_os("DOCKER_SOCKET").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/var/run/docker.sock"));
    let cgroup = std::env::var_os("HOST_CGROUP").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/host/cgroup"));
    let agent = Arc::new(Agent { key: key.into_bytes(), snapshot: RwLock::new(json!({"containers": []})), seen: Mutex::new(HashMap::new()), docker: Docker { socket: docker_socket.clone() } });

    let collecting = agent.clone();
    tokio::spawn(async move {
        let mut collector = Collector { docker: Docker { socket: docker_socket }, cgroup, cpu: HashMap::new(), services_cpu: HashMap::new(), sizes: HashMap::new(), totals: json!({}), sized_at: 0 };
        loop {
            match collector.snapshot().await {
                Ok(v) => *collecting.snapshot.write().await = v,
                Err(error) => eprintln!("host agent: snapshot failed: {error}"),
            }
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    });

    let socket = dir.join("agent.sock");
    let _ = std::fs::remove_file(&socket);
    let listener = tokio::net::UnixListener::bind(&socket)?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666))?;
    }
    let app = Router::new().route("/snapshot", get(snapshot)).route("/containers/{id}/{action}", post(act)).with_state(agent);
    eprintln!("host agent: listening on {}", socket.display());
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(not(unix))]
pub async fn run() -> Result<()> {
    bail!("The host agent needs a unix host")
}

// ------------------------------------------------------------ Core API side

/// A signed request from the Core API to the agent.
pub(crate) async fn call(method: &str, path: &str) -> Result<Value> {
    let dir = agent_dir();
    let key = std::fs::read_to_string(dir.join("key")).context("The host agent is not running")?;
    let time = now_ms();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let signature = sign(key.trim().as_bytes(), method, path, time, &nonce);
    let (status, body) = unix_request(&dir.join("agent.sock"), method, path, &[("x-r9-time", time.to_string()), ("x-r9-nonce", nonce), ("x-r9-sign", signature)], 4 * 1024 * 1024, Duration::from_secs(70)).await?;
    match status {
        200 => Ok(serde_json::from_slice(&body)?),
        401 => bail!("The host agent refused the request"),
        404 => bail!("No such container"),
        409 => bail!("The agent does not stop itself"),
        other => bail!("The host agent answered {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_expire_and_bind_to_the_request() {
        let key = b"0123456789abcdef0123456789abcdef";
        let n = "0123456789abcdef";
        let sig = sign(key, "POST", "/containers/abc/restart", 1_000_000, n);
        assert!(verify(key, "POST", "/containers/abc/restart", 1_000_000, n, &sig, 1_010_000));
        assert!(!verify(key, "POST", "/containers/abc/stop", 1_000_000, n, &sig, 1_010_000), "another action");
        assert!(!verify(key, "POST", "/containers/abc/restart", 1_000_000, "fedcba9876543210", &sig, 1_010_000), "another nonce");
        assert!(!verify(key, "POST", "/containers/abc/restart", 1_000_000, n, &sig, 1_000_000 + MAX_SKEW_MS + 1), "too old");
        assert!(!verify(b"another key", "POST", "/containers/abc/restart", 1_000_000, n, &sig, 1_000_000));
        assert!(!verify(key, "POST", "/containers/abc/restart", 1_000_000, n, "zz", 1_000_000));
    }

    #[test]
    fn a_container_view_keeps_no_environment_or_labels() {
        let listed = json!({
            "Id": "0123456789abcdef", "Names": ["/samplevault-owner-api-1"], "Image": "ghcr.io/x/r9:abc", "State": "running", "Status": "Up 2 minutes (healthy)",
            "Labels": {"com.docker.compose.project": "samplevault-owner", "com.docker.compose.service": "api", "secret.token": "hunter2"}
        });
        let inspected = json!({
            "RestartCount": 2, "State": {"Health": {"Status": "healthy"}, "StartedAt": "2026-12-07T10:00:00Z", "OOMKilled": false},
            "HostConfig": {"NanoCpus": 1_000_000_000i64, "Memory": 1_073_741_824i64, "RestartPolicy": {"Name": "unless-stopped"}},
            "Config": {"Env": ["DATABASE_URL=postgres://user:pw@db/r9"]}
        });
        let stats = json!({
            "memory_stats": {"usage": 300, "stats": {"inactive_file": 100}},
            "networks": {"eth0": {"rx_bytes": 10, "tx_bytes": 20}, "eth1": {"rx_bytes": 1, "tx_bytes": 2}},
            "blkio_stats": {"io_service_bytes_recursive": [{"op": "read", "value": 5}, {"op": "Write", "value": 7}]},
            "pids_stats": {"current": 9}
        });
        let view = container_view(&listed, &inspected, &stats, 12.345, &HashMap::new());
        let text = view.to_string();
        assert!(!text.contains("hunter2") && !text.contains("postgres://") && !text.contains("DATABASE_URL"));
        assert_eq!((view["id"].as_str(), view["service"].as_str(), view["mem"].as_u64()), (Some("0123456789ab"), Some("api"), Some(200)));
        assert_eq!((view["netRx"].as_u64(), view["netTx"].as_u64(), view["blkWrite"].as_u64()), (Some(11), Some(22), Some(7)));
        assert_eq!((view["cpu"].as_f64(), view["cpuLimit"].as_f64(), view["restarts"].as_i64()), (Some(12.3), Some(1.0), Some(2)));
    }

    #[test]
    fn cpu_is_a_share_of_one_core() {
        let before = CpuMark { used: 0, at: 1000 };
        assert_eq!(cpu_percent(Some(before), CpuMark { used: 500_000_000, at: 2000 }), 50.0);
        assert_eq!(cpu_percent(None, CpuMark { used: 5, at: 2000 }), 0.0);
    }
}
