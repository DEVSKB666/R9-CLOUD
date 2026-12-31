//! Authenticated original-byte playback; no desktop derivative and no original staging.
use crate::{
    auth::Claims,
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
/// Public media surface is deliberately limited to health, grants and scoped bytes.
pub fn router(state: AppState) -> Router {
    if crate::pilot_media_cache::config(&state).is_some() {
        tokio::spawn(prefill(state.clone()));
    }
    let media = Router::new()
        .route(
            "/health",
            get(|| async { Json(json!({"ok":true,"revision":"full-listen-v2"})) }),
        )
        .route("/v1/playback-grants", post(grant))
        .route("/v1/playback-start", post(start))
        .route("/v1/stream/{id}", get(media))
        .route("/v1/original/{id}", get(original))
        .route("/v1/original/{id}/checksum", get(original_checksum))
        .route("/internal/metrics", get(internal_metrics))
        .layer(axum::extract::DefaultBodyLimit::max(2048))
        .with_state(state);
    crate::hardening::harden(media, crate::hardening::Limits::from_env(), false)
}
// Listening does not bootstrap users or wallets. The access query below requires
// an existing active account, combining publication and account checks in one trip.
pub struct Listener(Claims);
impl axum::extract::FromRequestParts<AppState> for Listener {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        s: &AppState,
    ) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(ApiError::unauthenticated)?;
        let claims = s.verifier.verify(token).await?;
        if s.config.owner_only && claims.sub != s.config.owner_user_id {
            return Err(ApiError::forbidden());
        }
        Ok(Self(claims))
    }
}
/// Published metadata and previews are open to everyone, signed in or not.
/// A token that is sent must still be valid, and an owner-only server stays closed.
pub struct Guest;
impl axum::extract::FromRequestParts<AppState> for Guest {
    type Rejection = ApiError;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        s: &AppState,
    ) -> Result<Self, ApiError> {
        if s.config.owner_only || parts.headers.contains_key(header::AUTHORIZATION) {
            Listener::from_request_parts(parts, s).await?;
        }
        Ok(Self)
    }
}
static GLOBAL: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
static WAITERS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
static GRANTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static FETCHED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
async fn metrics(s: &AppState) -> Value {
    let initial_bytes = initial_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner).bytes;
    json!({"enabled":enabled(s),"hostname":s.config.media_public_url,"grants":GRANTS.load(std::sync::atomic::Ordering::Relaxed),"upstreamBytes":FETCHED.load(std::sync::atomic::Ordering::Relaxed),"activeRanges":GLOBAL.get().map(|s|16-s.available_permits()).unwrap_or(0),"queuedRanges":WAITERS.get().map(|s|64-s.available_permits()).unwrap_or(0),"cache":crate::stream_cache::status().await,"initialRangeCache":{"bytes":initial_bytes,"limit":INITIAL_CACHE_LIMIT,"hits":INITIAL_HITS.load(std::sync::atomic::Ordering::Relaxed)}})
}
pub async fn internal_metrics(
    State(s): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let cap = headers
        .get("x-r9-internal")
        .and_then(|h| h.to_str().ok())
        .filter(|v| v.len() < 4096)
        .ok_or_else(ApiError::forbidden)?;
    let raw = crate::connections::unseal(&s.config, cap).map_err(|_| ApiError::forbidden())?;
    let expires = raw
        .strip_prefix("media-metrics:")
        .and_then(|v| v.parse::<i64>().ok())
        .ok_or_else(ApiError::forbidden)?;
    let now = chrono::Utc::now().timestamp();
    if expires < now || expires > now + 30 {
        return Err(ApiError::forbidden());
    }
    let mut value = metrics(&s).await;
    if headers.get("x-r9-cache-status").is_some_and(|v| v == "1") && crate::pilot_media_cache::config(&s).is_some() {
        value["cache"] = crate::pilot_media_cache::status(&s).await?;
    }
    Ok(Json(value))
}
pub async fn admin_status(State(s): State<AppState>, _: crate::rbac::Staff<crate::rbac::perm::Read>) -> ApiResult<Json<Value>> {
    let mut value = metrics(&s).await;
    if enabled(&s) {
        let base = std::env::var("MEDIA_INTERNAL_URL").unwrap_or("http://media:8788".into());
        if ["http://media:8788", "http://127.0.0.1:58788"].contains(&base.as_str()) {
            let cap = crate::connections::seal(
                &s.config,
                &format!("media-metrics:{}", chrono::Utc::now().timestamp() + 15),
            )?;
            let remote = async {
                let r = s
                    .http
                    .get(format!("{base}/internal/metrics"))
                    .header("x-r9-internal", cap)
                    .header("x-r9-cache-status", "1")
                    .timeout(Duration::from_secs(2))
                    .send()
                    .await?
                    .error_for_status()?;
                r.json::<Value>().await
            };
            match remote.await {
                Ok(remote) => {
                    value["service"] = remote;
                    value["serviceState"] = json!("online");
                }
                Err(_) => value["serviceState"] = json!("unavailable"),
            }
        }
    }
    Ok(Json(value))
}
#[derive(Serialize, Deserialize)]
struct Grant {
    user: String,
    sample: String,
    version: String,
    expires: i64,
    session: String,
    #[serde(default)]
    download: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verified: Option<VerifiedSource>,
}
#[derive(Deserialize)]
pub struct Input {
    sample_id: String,
}
#[derive(Deserialize)]
pub struct Capability {
    cap: String,
}
fn enabled(s: &AppState) -> bool {
    s.config.full_stream_enabled
}
static ACCESS_SNAPSHOTS: OnceLock<Mutex<HashMap<String, (Instant, String)>>> = OnceLock::new();
const INITIAL_BYTES: u64 = 256 * 1024;
const INITIAL_CACHE_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct InitialCache {
    entries: HashMap<(String, u64), (Bytes, u64)>,
    bytes: usize,
    clock: u64,
}

impl InitialCache {
    fn get(&mut self, key: &(String, u64)) -> Option<Bytes> {
        let (bytes, last_used) = self.entries.get_mut(key)?;
        self.clock += 1;
        *last_used = self.clock;
        Some(bytes.clone())
    }

    fn insert(&mut self, key: (String, u64), bytes: Bytes, limit: usize) {
        if bytes.len() > limit || self.get(&key).is_some() {
            return;
        }
        while self.bytes + bytes.len() > limit || self.entries.len() >= 1024 {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, (_, used))| used)
                .map(|(key, _)| key.clone()) else { return; };
            self.bytes -= self.entries.remove(&oldest).unwrap().0.len();
        }
        self.clock += 1;
        self.bytes += bytes.len();
        self.entries.insert(key, (bytes, self.clock));
    }
}

static INITIAL_CACHE: OnceLock<Mutex<InitialCache>> = OnceLock::new();
static INITIAL_HITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn initial_cache() -> &'static Mutex<InitialCache> {
    INITIAL_CACHE.get_or_init(Default::default)
}
fn access_key(s: &AppState, user: &str, id: &str) -> String {
    format!("{}:{user}:{id}", s.config.cloud_data_dir.display())
}
fn cached_version(key: &str) -> Option<String> {
    let mut cache = ACCESS_SNAPSHOTS
        .get_or_init(Default::default)
        .lock()
        .unwrap();
    cache.retain(|_, entry| entry.0.elapsed() < Duration::from_secs(30));
    cache.get(key).map(|entry| entry.1.clone())
}
async fn access(s: &AppState, user: &str, id: &str) -> ApiResult<String> {
    // Grant creation always queries current policy. Byte delivery can reuse that
    // exact user/asset/version snapshot inside the existing30-second access window.
    let row=sqlx::query("SELECT a.version,sa.payload AS source_payload FROM asset_registry a
        JOIN samples x ON x.id=a.id JOIN packs p ON p.id=x.pack_id JOIN users u ON u.id=$1
        LEFT JOIN source_assets sa ON sa.sample_id=x.id
        WHERE x.id=$2 AND x.status='published' AND p.status='published' AND u.status='active'")
        .bind(user).bind(id).fetch_optional(&s.db).await?;
    let key = access_key(s, user, id);
    let mut cache = ACCESS_SNAPSHOTS
        .get_or_init(Default::default)
        .lock()
        .unwrap();
    cache.retain(|_, entry| entry.0.elapsed() < Duration::from_secs(30));
    let Some(row) = row else {
        cache.remove(&key);
        return Err(ApiError::forbidden());
    };
    let mut version: String = row.get("version");
    if version.is_empty() {
        // Earlier ZIP imports stored the immutable archive version only in source_assets.
        if let Some(payload) = row.get::<Option<String>, _>("source_payload")
            .and_then(|payload| serde_json::from_str::<Value>(&payload).ok()) {
            version = payload["archiveVersion"].as_str()
                .or_else(|| payload["version"].as_str()).unwrap_or("").to_owned();
        }
    }
    if cache.len() < 4096 || cache.contains_key(&key) {
        cache.insert(key, (Instant::now(), version.clone()));
    }
    Ok(version)
}

fn throttle(user: &str) -> ApiResult<()> {
    static RATE: OnceLock<Mutex<HashMap<String, (Instant, u32)>>> = OnceLock::new();
    let mut map = RATE.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    map.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(60));
    if !map.contains_key(user) && map.len() >= 10000 {
        return Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "BUSY",
            "Playback service busy".into(),
        ));
    }
    let v = map.entry(user.into()).or_insert((Instant::now(), 0));
    v.1 += 1;
    if v.1 > 60 {
        return Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "RATE_LIMITED",
            "Too many playback requests".into(),
        ));
    }
    Ok(())
}
pub async fn grant(
    State(s): State<AppState>,
    headers: HeaderMap,
    Listener(user): Listener,
    Json(input): Json<Input>,
) -> ApiResult<(HeaderMap, Json<Value>)> {
    let listener = user.sub.clone();
    let (mut g, access_ms, source_ms) = authorize_playback(&s, user, input).await?;
    crate::admin_modules::record_usage(&s, &listener, "stream", &g.sample, &headers);
    let verified = g.verified.as_ref().ok_or_else(|| ApiError::config("Media source"))?;
    let (bytes, codec_start) = (verified.source.size, verified.codec_start);
    let url = grant_url(&s, &mut g)?;
    let preview = crate::derive::preview_for(&s, &g.sample).await.unwrap_or(None);
    Ok((
        HeaderMap::from_iter([(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"))]),
        Json(json!({"url":url.as_str(),"expiresAt":g.expires,"bytes":bytes,"version":g.version,"codecStart":codec_start,"preview":preview,"timing":{"accessMs":access_ms,"sourceMs":source_ms}})),
    ))
}

#[derive(Deserialize)]
pub struct LookupInput {
    ids: Vec<String>,
}

/// `POST /v1/previews/lookup`: preview descriptors for the sounds on screen, in one
/// round trip, so a click goes straight to the CDN without a per-play grant
/// (~300 ms to the API, measured). Open to guests: only previews of published sounds,
/// never the original (that needs [`grant`] or a download, both signed in).
pub async fn preview_lookup(
    State(s): State<AppState>,
    _: Guest,
    Json(input): Json<LookupInput>,
) -> ApiResult<(HeaderMap, Json<Value>)> {
    crate::admin_modules::require_cloud_available(&s).await?;
    if input.ids.len() > 200 {
        return Err(ApiError::bad("At most 200 sounds per lookup"));
    }
    if input.ids.iter().any(|id| id.len() > 64
        || !(uuid::Uuid::parse_str(id).is_ok() || r9_cloud_library::cloud::valid_sha(id)))
    {
        return Err(ApiError::bad("Invalid sample ID"));
    }
    // Not counted against the per-play throttle (it runs as rows scroll into view);
    // the API's per-IP rate limiter bounds it, tighter for guests.
    let previews = crate::derive::published_previews(&s, &input.ids).await?;
    Ok((
        HeaderMap::from_iter([(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"))]),
        Json(json!({"previews": previews})),
    ))
}

pub(crate) fn v3() -> bool {
    r9_cloud_library::env::var("PLAYBACK_V3").as_deref() == Ok("1")
}

async fn start(State(s): State<AppState>, Listener(user): Listener, Json(input): Json<Input>) -> ApiResult<Response> {
    if !v3() { return Err(ApiError::not_found()); }
    let (mut grant, access_ms, source_ms) = authorize_playback(&s, user, input).await?;
    let verified = grant.verified.as_ref().ok_or_else(|| ApiError::config("Media source"))?;
    let size = verified.source.size;
    let end = size.checked_sub(1).ok_or_else(ApiError::not_found)?.min(INITIAL_BYTES - 1);
    let codec = verified.codec_start;
    let url = grant_url(&s, &mut grant)?;
    let preview = crate::derive::preview_for(&s, &grant.sample).await.unwrap_or(None);
    let metadata = json!({"url":url.as_str(),"expiresAt":grant.expires,"bytes":size,"version":grant.version,"codecStart":codec,"preview":preview,
        "timing":{"accessMs":access_ms,"sourceMs":source_ms}});
    let headers = HeaderMap::from_iter([(header::RANGE, format!("bytes=0-{end}").parse().map_err(anyhow::Error::from)?)]);
    let mut response = serve_range(s, grant.sample.clone(), grant, Method::GET, headers, false).await?;
    let playback: axum::http::HeaderValue = metadata.to_string().parse().map_err(anyhow::Error::from)?;
    response.headers_mut().insert("x-r9-playback", playback.clone());
    response.headers_mut().insert("x-samplevault-playback", playback);
    Ok(response)
}

async fn authorize_playback(s: &AppState, user: Claims, input: Input) -> ApiResult<(Grant, f64, f64)> {
    crate::admin_modules::require_cloud_available(s).await?;
    if !enabled(&s) {
        return Err(ApiError::config("Full-length streaming"));
    }
    if input.sample_id.len() > 64
        || !(uuid::Uuid::parse_str(&input.sample_id).is_ok()
            || r9_cloud_library::cloud::valid_sha(&input.sample_id))
    {
        return Err(ApiError::bad("Invalid sample ID"));
    }
    throttle(&user.sub)?;
    let began = Instant::now();
    let version = access(s, &user.sub, &input.sample_id).await?;
    let access_ms = began.elapsed().as_secs_f64() * 1000.;
    let verified = verified_source(s, &input.sample_id, &version).await?;
    let source_ms = began.elapsed().as_secs_f64() * 1000. - access_ms;
    let expires = chrono::Utc::now().timestamp() + 120;
    let g = Grant {
        user: user.sub,
        sample: input.sample_id.clone(),
        version,
        expires,
        session: uuid::Uuid::new_v4().to_string(),
        download: false,
        verified: Some(verified),
    };
    GRANTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok((g, access_ms, source_ms))
}
fn grant_url(s: &AppState, grant: &mut Grant) -> ApiResult<url::Url> {
    let mut cap = crate::connections::seal(
        &s.config,
        &serde_json::to_string(grant).map_err(anyhow::Error::from)?,
    )?;
    if cap.len() > 8192 {
        grant.verified = None;
        cap = crate::connections::seal(
            &s.config,
            &serde_json::to_string(grant).map_err(anyhow::Error::from)?,
        )?;
    }
    let mut url = url::Url::parse(&s.config.media_public_url)
        .map_err(|_| ApiError::config("Media hostname"))?;
    let production = url.scheme() == "https"
        && url.host_str() == Some("cloud.r9clubradio.com")
        && url.port_or_known_default() == Some(443);
    let pilot = s.config.owner_pilot
        && s.config.vps_auth.is_some()
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(18788);
    if !(production || pilot)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
    {
        return Err(ApiError::config("Media hostname"));
    }
    let route = if grant.download { "original" } else { "stream" };
    url.set_path(&format!("/v1/{route}/{}", grant.sample));
    url.query_pairs_mut().append_pair("cap", &cap);
    Ok(url)
}

pub(crate) async fn download_manifest(
    s: &AppState,
    id: &str,
    user: &str,
    sample: Value,
) -> ApiResult<Value> {
    if !enabled(s) {
        return Err(ApiError::config("Original streaming"));
    }
    throttle(user)?;
    let version = access(s, user, id).await?;
    let verified = verified_source(s, id, &version).await?;
    let bytes = verified.source.size;
    if bytes > 512 * 1024 * 1024 {
        return Err(ApiError::bad(
            "Original exceeds the supported 512 MiB download size",
        ));
    }
    let sha = drive_sha(&verified.source);
    let mut grant = Grant {
        user: user.to_owned(),
        sample: id.to_owned(),
        version,
        expires: chrono::Utc::now().timestamp() + 120,
        session: uuid::Uuid::new_v4().to_string(),
        download: true,
        verified: Some(verified),
    };
    let url = grant_url(s, &mut grant)?;
    let checksum = if sha.is_none() {
        let mut checksum = url.clone();
        checksum.set_path(&format!("/v1/original/{id}/checksum"));
        Some(checksum.to_string())
    } else {
        None
    };
    Ok(
        json!({"sample":sample,"url":url.as_str(),"bytes":bytes,"sha256":sha,"checksumUrl":checksum,
        "version":grant.version,"expiresIn":120}),
    )
}

fn drive_sha(source: &crate::source_delivery::StreamLocation) -> Option<String> {
    let sha = &source.file.sha256_checksum;
    (source.archive.is_none() && source.offset == 0 && r9_cloud_library::cloud::valid_sha(sha))
        .then(|| sha.to_ascii_lowercase())
}

/// Strict single-range grammar. A request reads at most 1 MiB.
pub(crate) fn range(value: &str, size: u64) -> Result<(u64, u64), ()> {
    single_range(value, size, 1024 * 1024)
}

fn single_range(value: &str, size: u64, max: u64) -> Result<(u64, u64), ()> {
    let v = value.strip_prefix("bytes=").ok_or(())?;
    if v.contains(',') || v.chars().any(char::is_whitespace) || size == 0 {
        return Err(());
    }
    let (a, b) = v.split_once('-').ok_or(())?;
    let number = |v: &str| -> Result<u64, ()> {
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return Err(());
        }
        v.parse().map_err(|_| ())
    };
    let (start, end) = if a.is_empty() {
        let n = number(b)?;
        if n == 0 {
            return Err(());
        }
        (size.saturating_sub(n), size - 1)
    } else {
        let start = number(a)?;
        let end = if b.is_empty() {
            size - 1
        } else {
            number(b)?.min(size - 1)
        };
        (start, end)
    };
    if start >= size || end < start {
        return Err(());
    }
    let end = if b.is_empty() {
        end.min(start.saturating_add(max - 1))
    } else {
        end
    };
    if end - start + 1 > max {
        return Err(());
    }
    Ok((start, end))
}
fn scoped_slot(key: String) -> ApiResult<tokio::sync::OwnedSemaphorePermit> {
    static LIMITS: OnceLock<Mutex<HashMap<String, std::sync::Weak<tokio::sync::Semaphore>>>> =
        OnceLock::new();
    let sem = {
        let mut map = LIMITS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, v| v.strong_count() > 0);
        let sem = map
            .get(&key)
            .and_then(|v| v.upgrade())
            .unwrap_or_else(|| Arc::new(tokio::sync::Semaphore::new(2)));
        map.insert(key, Arc::downgrade(&sem));
        sem
    };
    sem.try_acquire_owned().map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "BUSY",
            "Concurrent stream limit reached".into(),
        )
    })
}
async fn session_access(s: &AppState, g: &Grant) -> ApiResult<()> {
    if cached_version(&access_key(s, &g.user, &g.sample)).as_deref() == Some(g.version.as_str()) {
        return Ok(());
    }
    let version = access(s, &g.user, &g.sample).await?;
    if version != g.version {
        return Err(ApiError::forbidden());
    }
    Ok(())
}
#[derive(Clone, Serialize, Deserialize)]
struct VerifiedSource {
    checked_at: i64,
    #[serde(default)]
    codec_start: Option<u64>,
    source: crate::source_delivery::StreamLocation,
}
impl VerifiedSource {
    fn fresh(&self) -> bool {
        let age = chrono::Utc::now().timestamp() - self.checked_at;
        (0..30).contains(&age) && self.source.local.as_ref().is_none_or(|p| p.is_file())
    }
}
// Share source verification/ZIP preparation across grants for the same asset. Access
// policy is still checked separately for every grant/session. No audio bytes stored.
async fn verified_source(s: &AppState, id: &str, version: &str) -> ApiResult<VerifiedSource> {
    type Cache = Mutex<HashMap<String, VerifiedSource>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    static FLIGHTS: OnceLock<Mutex<HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    let key = format!("{}:{id}:{version}", s.config.cloud_data_dir.display());
    let cached = || {
        let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        cache.retain(|_, entry| entry.fresh());
        cache.get(&key).cloned()
    };
    if let Some(source) = cached() {
        return Ok(source);
    }
    let flight = {
        let mut flights = FLIGHTS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        flights.retain(|_, entry| entry.strong_count() > 0);
        if let Some(lock) = flights.get(&key).and_then(std::sync::Weak::upgrade) {
            lock
        } else {
            if flights.len() >= 4096 {
                return Err(ApiError(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "BUSY",
                    "Source verification busy".into(),
                ));
            }
            let lock = Arc::new(tokio::sync::Mutex::new(()));
            flights.insert(key.clone(), Arc::downgrade(&lock));
            lock
        }
    };
    let _guard = flight.lock().await;
    if let Some(source) = cached() {
        return Ok(source);
    }
    let checked_at = chrono::Utc::now().timestamp();
    let source = s.sources.stream_source(s, id).await?;
    let codec_start = if s.config.vps_auth.is_some() {
        // Header probing is done by the incremental decoder from the first ranges.
        None
    } else {
        s.sources
            .codec_start(s, &source)
            .await
            .map_err(|_| ApiError::conflict("Encoded metadata could not be inspected"))?
    };
    let verified = VerifiedSource {
        checked_at,
        source,
        codec_start,
    };
    let mut cache = CACHE.get().unwrap().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() < 4096 {
        cache.insert(key, verified.clone());
    }
    Ok(verified)
}
async fn source_metadata(
    s: &AppState,
    g: &Grant,
) -> ApiResult<crate::source_delivery::StreamLocation> {
    // The encrypted, authenticated grant carries the already checked source for at
    // most the same30-second freshness window. It never exposes raw Drive metadata.
    if let Some(source) = g.verified.as_ref().filter(|entry| entry.fresh()) {
        return Ok(source.source.clone());
    }
    Ok(verified_source(s, &g.sample, &g.version).await?.source)
}
pub async fn media(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<Capability>,
    method: Method,
    headers: HeaderMap,
) -> ApiResult<Response> {
    scoped_media(s, id, q, method, headers, false).await
}

async fn original(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<Capability>,
    method: Method,
    headers: HeaderMap,
) -> ApiResult<Response> {
    scoped_media(s, id, q, method, headers, true).await
}

async fn original_checksum(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<Capability>,
) -> ApiResult<(HeaderMap, Json<Value>)> {
    let grant = open_grant(&s, &id, q, true).await?;
    let source = source_metadata(&s, &grant).await?;
    let checksum = drive_sha(&source)
        .or_else(|| crate::zip_stream::checksum(&s, &id, &source))
        .ok_or_else(|| ApiError::conflict("Checksum unavailable. Retry the download."))?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    Ok((
        headers,
        Json(json!({"sha256":checksum,"version":grant.version})),
    ))
}

async fn open_grant(s: &AppState, id: &str, q: Capability, download: bool) -> ApiResult<Grant> {
    if !enabled(s) || q.cap.len() > 8192 || (download && s.config.vps_auth.is_none()) {
        return Err(ApiError::forbidden());
    }
    let raw = crate::connections::unseal(&s.config, &q.cap).map_err(|_| ApiError::forbidden())?;
    let g: Grant = serde_json::from_str(&raw).map_err(|_| ApiError::forbidden())?;
    let now = chrono::Utc::now().timestamp();
    if g.sample != id || g.download != download || g.expires < now || g.expires > now + 120 {
        return Err(ApiError::forbidden());
    }
    session_access(s, &g).await?;
    Ok(g)
}

async fn scoped_media(
    s: AppState,
    id: String,
    q: Capability,
    method: Method,
    headers: HeaderMap,
    download: bool,
) -> ApiResult<Response> {
    let g = open_grant(&s, &id, q, download).await?;
    serve_range(s, id, g, method, headers, download).await
}

async fn prefill(s: AppState) {
    use crate::pilot_media_cache::{self as cache, Tier};
    let mut cursor = String::new();
    let mut refused = HashMap::new();
    loop {
        let page = sqlx::query("SELECT s.id,s.bytes,a.version,sa.payload FROM samples s
            JOIN packs p ON p.id=s.pack_id JOIN asset_registry a ON a.id=s.id JOIN source_assets sa ON sa.sample_id=s.id
            WHERE s.id>$1 AND s.status='published' AND p.status='published' ORDER BY s.id LIMIT 64")
            .bind(&cursor).fetch_all(&s.db).await;
        let Ok(page) = page else { tokio::time::sleep(Duration::from_secs(10)).await; continue; };
        if page.is_empty() {
            cursor.clear();
            refused.clear();
            tokio::time::sleep(Duration::from_secs(300)).await;
            continue;
        }
        for row in page {
            let id: String = row.get("id");
            cursor = id.clone();
            let version: String = row.get("version");
            let payload = serde_json::from_str::<Value>(&row.get::<String,_>("payload")).unwrap_or_default();
            let size = row.get::<i64,_>("bytes").max(0) as u64;
            if size == 0 { continue; }
            let archive = payload["manifest"]["method"].as_u64() == Some(8);
            let tier = if archive { Tier::Archive } else { Tier::Prefix };
            let length = if archive { size } else { size.min(cache::PREFIX) };
            let key = cache::object_key(tier, &id, &version, 0, length);
            if cache::contains(&s, &key).await.unwrap_or(true) || !cache::still_has_room(&s, &mut refused, tier, length).await {
                continue;
            }
            while GLOBAL.get().is_some_and(|sem| sem.available_permits() < 16) {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            let prepare = async {
                let verified = verified_source(&s, &id, &version).await?;
                let size = verified.source.size;
                let end = size.checked_sub(1).ok_or_else(ApiError::not_found)?.min(INITIAL_BYTES - 1);
                let grant = Grant { user: "owner-cache-prefill".into(), sample: id.clone(), version,
                    expires: 0, download: false, session: String::new(), verified: Some(verified) };
                let headers = HeaderMap::from_iter([(header::RANGE, format!("bytes=0-{end}").parse().map_err(anyhow::Error::from)?)]);
                let response = serve_range(s.clone(), id, grant, Method::GET, headers, false).await?;
                if response.status() == StatusCode::PARTIAL_CONTENT {
                    let first = axum::body::to_bytes(response.into_body(), INITIAL_BYTES as usize).await.map_err(anyhow::Error::from)?;
                    if !archive && first.len() as u64 == length {
                        let _ = cache::store(&s, tier, key, length, first.into()).await;
                    }
                }
                Ok::<(), ApiError>(())
            };
            let _ = tokio::time::timeout(Duration::from_secs(8), prepare).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

async fn serve_range(s: AppState, id: String, g: Grant, method: Method, headers: HeaderMap, download: bool) -> ApiResult<Response> {
    use crate::pilot_media_cache::{self as pilot_cache, Tier};
    let user_slot = scoped_slot(format!("user:{}", g.user))?;

    let waiting = WAITERS
        .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(64)))
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                "BUSY",
                "Playback queue full".into(),
            )
        })?;
    let slot = tokio::time::timeout(
        Duration::from_millis(500),
        GLOBAL
            .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(16)))
            .clone()
            .acquire_owned(),
    )
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "BUSY",
            "Playback queue busy".into(),
        )
    })?
    .map_err(|_| ApiError::config("Media service"))?;
    drop(waiting);
    let source = source_metadata(&s, &g).await?;
    if crate::connections::rejected(&s.config)? {
        return Err(anyhow::Error::from(crate::sources::DriveReauthRequired).into());
    }
    let size = source.size;
    let build = |status: StatusCode, len: u64| {
        Response::builder()
            .status(status)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::CONTENT_LENGTH, len)
    };
    if method == Method::HEAD {
        return Ok(build(StatusCode::OK, size).body(Body::empty()).unwrap());
    }
    let value = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::bad("A single byte range is required"))?;
    let requested = if download {
        single_range(value, size, 512 * 1024 * 1024)
    } else {
        range(value, size)
    };
    let (start, end) = match requested {
        Ok(v) => v,
        Err(_) => {
            return Ok(Response::builder()
                .status(416)
                .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                .body(Body::empty())
                .unwrap())
        }
    };
    let expected = format!("bytes {start}-{end}/{size}");
    let deflated = source.archive.as_ref().is_some_and(|entry| entry.method == 8);
    let initial_key = (s.config.owner_pilot && !download && !deflated && start == 0 && end < INITIAL_BYTES)
        .then(|| (format!("{}:{id}:{}", s.config.cloud_data_dir.display(), g.version), end));
    let initial_hit = initial_key.as_ref().and_then(|key| initial_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(key));
    if let Some(bytes) = initial_hit {
        INITIAL_HITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let body = async_stream::stream! {
            let _permits = (slot, user_slot);
            yield Ok::<_, std::io::Error>(bytes);
        };
        return Ok(build(StatusCode::PARTIAL_CONTENT, end - start + 1)
            .header(header::CONTENT_RANGE, expected).body(Body::from_stream(body)).unwrap());
    }
    let pilot = !download && pilot_cache::config(&s).is_some();
    let tier = if deflated { Tier::Archive } else if start == 0 && end < INITIAL_BYTES { Tier::Prefix } else { Tier::Seek };
    let (object_start, object_bytes, offset) = if deflated { (0, size, start) } else { (start, end - start + 1, 0) };
    let pilot_key = pilot.then(|| pilot_cache::object_key(tier, &id, &g.version, object_start, object_bytes));
    if let Some(key) = pilot_key.as_ref() {
        if let Some((mut response, lease)) = pilot_cache::lookup(&s, tier, key, offset, offset + end - start).await {
            let body = async_stream::try_stream! {
                let _permits = (slot, user_slot, lease);
                let mut remaining = end - start + 1;
                while let Some(chunk) = response.chunk().await.map_err(|e| std::io::Error::other(e.without_url()))? {
                    remaining = remaining.checked_sub(chunk.len() as u64).ok_or_else(|| std::io::Error::other("Cache range overflow"))?;
                    yield chunk;
                }
                if remaining != 0 { Err(std::io::Error::other("Truncated cache range"))?; }
            };
            return Ok(build(StatusCode::PARTIAL_CONTENT, end - start + 1)
                .header(header::CONTENT_RANGE, expected).body(Body::from_stream(futures_util::StreamExt::map(
                    body, |v: Result<Bytes, std::io::Error>| v))).unwrap());
        }
    }
    if (download && drive_sha(&source).is_none()) || deflated {
        let spool = crate::zip_stream::acquire(&s, &id, &source, download)?;
        if let Some(key) = pilot_key {
            spool.clone().cache_verified(s.clone(), key, size);
        }
        return Ok(build(StatusCode::PARTIAL_CONTENT, end - start + 1)
            .header(header::CONTENT_RANGE, expected)
            .body(spool.body(start, end, vec![slot, user_slot]))
            .unwrap());
    }
    if let Some(path) = source.local {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let file = std::fs::File::open(path).map_err(anyhow::Error::from)?;
        fs2::FileExt::try_lock_shared(&file).map_err(anyhow::Error::from)?;
        let mut file = tokio::fs::File::from_std(file);
        file.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(anyhow::Error::from)?;
        let body = async_stream::try_stream! {let _slot=slot;let _user=user_slot;let mut stream=tokio_util::io::ReaderStream::new(file.take(end-start+1));while let Some(bytes)=futures_util::StreamExt::next(&mut stream).await {yield bytes?;}};
        return Ok(build(StatusCode::PARTIAL_CONTENT, end - start + 1)
            .header(header::CONTENT_RANGE, expected)
            .body(Body::from_stream(futures_util::StreamExt::map(
                body,
                |v: Result<axum::body::Bytes, std::io::Error>| v,
            )))
            .unwrap());
    }
    let cache_plan = if download || initial_key.is_some() || s.config.owner_pilot && v3() {
        crate::stream_cache::Plan::Bypass
    } else {
        let lookup = crate::stream_cache::begin(&s, &id, &g.version, start, end);
        if s.config.vps_auth.is_some() {
            tokio::time::timeout(Duration::from_millis(600), lookup)
                .await
                .unwrap_or(crate::stream_cache::Plan::Bypass)
        } else {
            lookup.await
        }
    };
    let mut leader = None;
    let cached = match cache_plan {
        crate::stream_cache::Plan::Hit(bytes, lease) => Some((bytes, lease)),
        crate::stream_cache::Plan::Wait(waiter) if s.config.vps_auth.is_some() => {
            tokio::time::timeout(Duration::from_millis(350), waiter.read())
                .await
                .unwrap_or(None)
        }
        crate::stream_cache::Plan::Wait(waiter) => waiter.read().await,
        crate::stream_cache::Plan::Leader(plan) => {
            leader = Some(plan);
            None
        }
        crate::stream_cache::Plan::Bypass => None,
    };
    if let Some((bytes, lease)) = cached {
        let body = async_stream::stream! {let _slot=slot;let _user=user_slot;let _lease=lease;yield Ok::<_,std::io::Error>(axum::body::Bytes::copy_from_slice(&bytes));};
        return Ok(build(StatusCode::PARTIAL_CONTENT, end - start + 1)
            .header(header::CONTENT_RANGE, expected)
            .body(Body::from_stream(body))
            .unwrap());
    }
    let asset_slot = scoped_slot(format!("asset:{id}"))?;
    let upstream_start = source.offset + start;
    let upstream_end = source.offset + end;
    let upstream_size = source
        .file
        .size
        .parse::<u64>()
        .map_err(anyhow::Error::from)?;
    let upstream_expected = format!("bytes {upstream_start}-{upstream_end}/{upstream_size}");
    static COOLDOWN: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    if COOLDOWN.load(std::sync::atomic::Ordering::Relaxed) > crate::routes::now() {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "SOURCE_THROTTLED",
            "Source temporarily busy; retry shortly".into(),
        ));
    }
    let response = s
        .http
        .get(format!("{}/files/{}", s.sources.api(), source.file.id))
        .query(&[("alt", "media"), ("supportsAllDrives", "true")])
        .bearer_auth(s.sources.token(&s).await?)
        .header(
            header::RANGE,
            format!("bytes={upstream_start}-{upstream_end}"),
        )
        .timeout(Duration::from_secs(if download { 300 } else { 15 }))
        .send()
        .await
        .map_err(|error| anyhow::Error::from(error.without_url()))?;
    if response.status() == StatusCode::NOT_FOUND {
        return Err(crate::source_delivery::SourceIssue::Missing.into());
    }
    if matches!(response.status().as_u16(), 429 | 503) {
        COOLDOWN.store(
            crate::routes::now() + 10000,
            std::sync::atomic::Ordering::Relaxed,
        );
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "SOURCE_THROTTLED",
            "Source temporarily busy; retry shortly".into(),
        ));
    }
    if response.status() != StatusCode::PARTIAL_CONTENT
        || response
            .headers()
            .get(header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            != Some(upstream_expected.as_str())
        || response.content_length() != Some(end - start + 1)
    {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "INVALID_RANGE_RESPONSE",
            "Source did not honor byte range".into(),
        ));
    }
    let body = async_stream::try_stream! {
        let _slot = slot;
        let _user = user_slot;
        let _asset = asset_slot;
        let mut response = response;
        let mut received = 0;
        let mut cache_bytes = Vec::new();
        let mut initial_key = initial_key;
        let mut pilot_key = pilot_key;
        while let Some(chunk) = response.chunk().await.map_err(std::io::Error::other)? {
            received += chunk.len() as u64;
            FETCHED.fetch_add(chunk.len() as u64, std::sync::atomic::Ordering::Relaxed);
            if received > end - start + 1 {
                Err(std::io::Error::other("Range overflow"))?;
            }
            if leader.is_some() || initial_key.is_some() || pilot_key.is_some() {
                cache_bytes.extend_from_slice(&chunk);
                if received == end - start + 1 {
                    let bytes = std::mem::take(&mut cache_bytes);
                    if let Some(plan) = leader.take() {
                        tokio::spawn(plan.finish(bytes));
                    } else {
                        let bytes = Bytes::from(bytes);
                        if let Some(key) = initial_key.take() {
                            initial_cache().lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(key, bytes.clone(), INITIAL_CACHE_LIMIT);
                        }
                        if let Some(key) = pilot_key.take() {
                            let state = s.clone();
                            tokio::spawn(async move { let _ = pilot_cache::store(&state, tier, key, received, bytes.into()).await; });
                        }
                    }
                }
            }
            yield chunk;
        }
        if received != end - start + 1 {
            Err(std::io::Error::other("Truncated range"))?;
        }
    };
    Ok(build(StatusCode::PARTIAL_CONTENT, end - start + 1)
        .header(header::CONTENT_RANGE, expected)
        .body(Body::from_stream(futures_util::StreamExt::map(
            body,
            |item: Result<axum::body::Bytes, std::io::Error>| item,
        )))
        .unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initial_range_cache_evicts_least_recently_used_version() {
        let mut cache = InitialCache::default();
        let old = ("audio:version-one".into(), 2);
        let current = ("audio:version-two".into(), 2);
        let other = ("other:version-one".into(), 2);
        cache.insert(old.clone(), Bytes::from_static(b"old"), 6);
        cache.insert(current.clone(), Bytes::from_static(b"new"), 6);
        assert_eq!(cache.get(&current).unwrap(), b"new"[..]);
        cache.insert(other.clone(), Bytes::from_static(b"two"), 6);
        assert!(cache.get(&old).is_none());
        assert_eq!(cache.get(&current).unwrap(), b"new"[..]);
        assert_eq!(cache.get(&other).unwrap(), b"two"[..]);
        assert_eq!(cache.bytes, 6);
    }
    #[test]
    fn access_snapshot_expires_without_extending_on_reads() {
        let key = "expiry-fixture";
        ACCESS_SNAPSHOTS
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert(
                key.into(),
                (Instant::now() - Duration::from_secs(31), "v1".into()),
            );
        assert!(cached_version(key).is_none());
        ACCESS_SNAPSHOTS
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .insert(key.into(), (Instant::now(), "v2".into()));
        assert_eq!(cached_version(key).as_deref(), Some("v2"));
        ACCESS_SNAPSHOTS.get().unwrap().lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(key);
    }
    #[test]
    fn source_proof_never_extends_verification_past_thirty_seconds() {
        let now = chrono::Utc::now().timestamp();
        let mut proof = VerifiedSource {
            checked_at: now,
            codec_start: None,
            source: crate::source_delivery::StreamLocation {
                file: Default::default(),
                size: 1,
                offset: 0,
                local: None,
                codec_hint: String::new(),
                archive: None,
            },
        };
        assert!(proof.fresh());
        proof.checked_at = now - 30;
        assert!(!proof.fresh());
        proof.checked_at = now + 2;
        assert!(!proof.fresh());
        proof.checked_at = now;
        proof.source.local = Some(std::path::PathBuf::from("/missing-r9-test-member"));
        assert!(!proof.fresh());
    }
    #[test]
    fn strict_single_ranges() {
        assert_eq!(range("bytes=0-99", 1000), Ok((0, 99)));
        assert_eq!(range("bytes=-10", 1000), Ok((990, 999)));
        assert_eq!(range("bytes=999-", 1000), Ok((999, 999)));
        for v in [
            "bytes=-0",
            "bytes=1000-",
            "bytes=4-3",
            "bytes=0-1,4-5",
            "bytes=+1-2",
            "bytes=0- 3",
            "bytes=0--1",
        ] {
            assert!(range(v, 1000).is_err(), "{v}");
        }
        assert!(range("bytes=0-2097151", 3000000).is_err());
    }
    #[test]
    fn leases_release_after_cancel() {
        let a = scoped_slot("test:lease".into()).unwrap();
        let b = scoped_slot("test:lease".into()).unwrap();
        assert!(scoped_slot("test:lease".into()).is_err());
        drop(a);
        assert!(scoped_slot("test:lease".into()).is_ok());
        drop(b);
    }
}
