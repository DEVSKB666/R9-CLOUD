//! Seekable encoded source held exclusively in RAM. No file APIs.
use crate::{remote, State};
use crate::playback_issue::PlaybackIssue;
use anyhow::{ensure, Context, Result};
use r9_cloud_library::audio::MediaSource;
use std::{
    collections::VecDeque,
    io::{Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
};
pub struct ListenSource {
    state: State,
    id: String,
    url: url::Url,
    size: u64,
    codec_start: Option<u64>,
    position: u64,
    page: Option<Page>,
    ahead: Option<Page>,
    recent: VecDeque<Page>,
    seek: Option<(Arc<AtomicU64>, u64)>,
    seek_page: bool,
    expires: i64,
    version: String,
    cancel: Arc<AtomicBool>,
    read_issue: Arc<Mutex<Option<PlaybackIssue>>>,
    runtime: tokio::runtime::Handle,
}
// One speculative source only: a short-lived grant and <=256 KiB encoded RAM page.
// The click takes this same task, including an in-flight grant, instead of issuing it twice.
struct WarmEntry {
    id: String,
    cancel: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<Result<ListenSource>>,
    created: std::time::Instant,
}
impl Drop for WarmEntry {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.task.abort();
    }
}
static WARM: std::sync::OnceLock<tokio::sync::Mutex<Option<WarmEntry>>> = std::sync::OnceLock::new();
fn warm_slot() -> &'static tokio::sync::Mutex<Option<WarmEntry>> {
    WARM.get_or_init(|| tokio::sync::Mutex::new(None))
}
pub(crate) async fn warm(state: State, id: String) {
    let mut slot = warm_slot().lock().await;
    if slot.as_ref().is_some_and(|e| e.id == id && e.created.elapsed().as_secs() < 15) {
        return;
    }
    // Dropping the previous entry cancels both grant lookup and range transport.
    *slot = None;
    let cancel = Arc::new(AtomicBool::new(false));
    let token = cancel.clone();
    let asset = id.clone();
    let task = tokio::spawn(async move {
        let mut source = ListenSource::open_cold(state, asset, token).await?;
        if source.page.is_none() { source.fill()?; }
        Ok(source)
    });
    let created = std::time::Instant::now();
    *slot = Some(WarmEntry { id, cancel, task, created });
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        let mut slot = warm_slot().lock().await;
        if slot.as_ref().is_some_and(|e| e.created == created) {
            *slot = None;
        }
    });
}
// Transport fills at most one requested range in RAM independently of decoder pace.
// Decoder reads become available with the first valid chunk, before the range completes.
struct Page {
    start: u64,
    end: u64,
    shared: Arc<PageData>,
    stopped: Arc<AtomicBool>,
}
#[derive(Default)]
struct PageState {
    bytes: Vec<u8>,
    done: bool,
    error: Option<PlaybackIssue>,
}
struct PageData {
    state: Mutex<PageState>,
    changed: Condvar,
    expected: usize,
}
impl PageData {
    fn push(&self, bytes: &[u8]) -> Result<()> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ensure!(
            state.bytes.len() + bytes.len() <= self.expected,
            "Streaming response overflow"
        );
        state.bytes.extend_from_slice(bytes);
        self.changed.notify_all();
        Ok(())
    }
    fn finish(&self, error: Option<PlaybackIssue>) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.error = error;
        state.done = true;
        self.changed.notify_all();
    }
}
impl Page {
    fn new(start: u64, end: u64) -> Self {
        let expected = (end - start + 1) as usize;
        assert!(expected > 0 && expected <= 1024 * 1024);
        Self {
            start,
            end,
            shared: Arc::new(PageData {
                state: Mutex::new(PageState {
                    bytes: Vec::with_capacity(expected),
                    ..Default::default()
                }),
                changed: Default::default(),
                expected,
            }),
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }
    fn read_at(
        &self,
        offset: usize,
        out: &mut [u8],
        cancel: &AtomicBool,
        seek: Option<(&AtomicU64, u64)>,
    ) -> std::io::Result<usize> {
        let mut state = self.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if cancel.load(Ordering::Acquire) || self.stopped.load(Ordering::Acquire)
                || seek.is_some_and(|(latest, generation)| latest.load(Ordering::Acquire) != generation) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionAborted,
                    "Playback cancelled",
                ));
            }
            if offset < state.bytes.len() {
                let n = out.len().min(state.bytes.len() - offset);
                out[..n].copy_from_slice(&state.bytes[offset..offset + n]);
                return Ok(n);
            }
            if let Some(error) = state.error {
                return Err(std::io::Error::other(error));
            }
            if state.done {
                return Ok(0);
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, std::time::Duration::from_millis(20))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }
}
impl Drop for Page {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.shared.changed.notify_all();
    }
}
async fn page_cancelled(stopped: &AtomicBool, cancel: &AtomicBool) {
    while !stopped.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
async fn fetch_page(
    client: reqwest::Client,
    url: url::Url,
    size: u64,
    start: u64,
    end: u64,
    page: Arc<PageData>,
    stopped: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
) -> Result<()> {
    let before = page.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bytes.len();
    let first = fetch_range(&client, &url, size, start, end, page.clone(), stopped.clone(), cancel.clone()).await;
    if matches!(first.as_ref().err().and_then(|e| e.downcast_ref::<PlaybackIssue>()), Some(PlaybackIssue::Network))
        && !stopped.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
        let gained = page.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bytes.len() - before;
        let next = start + gained as u64;
        if next <= end { return fetch_range(&client, &url, size, next, end, page, stopped, cancel).await; }
        return Ok(());
    }
    first
}

async fn fetch_range(
    client: &reqwest::Client, url: &url::Url, size: u64, start: u64, end: u64,
    page: Arc<PageData>, stopped: Arc<AtomicBool>, cancel: Arc<AtomicBool>,
) -> Result<()> {
    let began = std::time::Instant::now();
    let mut attempt = 0;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(12);
    let response = loop {
        let response = tokio::select! {
            response=tokio::time::timeout(deadline.saturating_duration_since(tokio::time::Instant::now()),
                client.get(url.clone()).header("Range",format!("bytes={start}-{end}")).timeout(std::time::Duration::from_secs(20)).send()) =>
                    response.map_err(|_|PlaybackIssue::Network)?.map_err(|_|PlaybackIssue::Network)?,
            _=page_cancelled(&stopped,&cancel)=>anyhow::bail!("Playback cancelled"),
        };
        if matches!(response.status().as_u16(), 429 | 503) && attempt < 2 && tokio::time::Instant::now() + std::time::Duration::from_millis(600) < deadline {
            tokio::select! {_=tokio::time::sleep(std::time::Duration::from_millis(250<<attempt))=>{},_=page_cancelled(&stopped,&cancel)=>anyhow::bail!("Playback cancelled")};
            attempt += 1;
            continue;
        }
        break response;
    };
    receive_page(response, size, start, end, page, stopped, cancel, began).await
}

async fn receive_page(
    mut response: reqwest::Response, size: u64, start: u64, end: u64,
    page: Arc<PageData>, stopped: Arc<AtomicBool>, cancel: Arc<AtomicBool>,
    #[cfg_attr(not(any(test, dev)), allow(unused_variables))] began: std::time::Instant,
) -> Result<()> {
    if !response.status().is_success() {
        if matches!(response.status().as_u16(), 409 | 424) {
            return crate::remote::response(response).await.map(|_| ());
        }
        return Err(PlaybackIssue::from_http(response.status().as_u16()).into());
    }
    ensure!(
        response.status() == reqwest::StatusCode::PARTIAL_CONTENT
            && response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                == Some(format!("bytes {start}-{end}/{size}").as_str())
            && response.content_length() == Some(end - start + 1),
        "Invalid streaming range response"
    );
    #[cfg(any(test, dev))]
    let headers_ms = began.elapsed().as_secs_f64() * 1000.;
    let mut received = 0;
    loop {
        let chunk = tokio::select! {
            chunk=tokio::time::timeout(std::time::Duration::from_secs(8), response.chunk()) =>
                chunk.map_err(|_|PlaybackIssue::Network)?.map_err(|_|PlaybackIssue::Network)?,
            _=page_cancelled(&stopped,&cancel)=>anyhow::bail!("Playback cancelled")
        };
        let Some(bytes) = chunk else { break };
        #[cfg(any(test, dev))]
        if received == 0 && !bytes.is_empty() && r9_cloud_library::env::var_os("TRACE_LISTEN").is_some() {
            println!("listen rangeStart={start} headersMs={headers_ms:.1} firstByteMs={:.1}", began.elapsed().as_secs_f64() * 1000.);
        }
        page.push(&bytes)?;
        received += bytes.len();
    }
    ensure!(
        received as u64 == end - start + 1,
        "Truncated streaming response"
    );
    #[cfg(any(test, dev))]
    if r9_cloud_library::env::var_os("TRACE_LISTEN").is_some() {
        println!(
            "range={start}-{end}, headersMs={headers_ms:.1}, totalMs={:.1}",
            began.elapsed().as_secs_f64() * 1000.
        );
    }
    Ok(())
}
/// Prime DNS/TLS with metadata only, while the desktop opens its library.
pub(crate) async fn warm_connection(client: reqwest::Client) {
    let Ok(mut response) = client
        .get(if remote::owner_pilot() { "http://127.0.0.1:18788/health" } else { "https://cloud.r9clubradio.com/health" })
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
    else {
        return;
    };
    if !response.status().is_success() {
        return;
    }
    let mut bytes = 0;
    while let Ok(Some(chunk)) = response.chunk().await {
        bytes += chunk.len();
        if bytes > 1024 {
            break;
        }
    }
}
pub(crate) async fn playback_grant(state: &State, id: &str) -> Result<serde_json::Value> {
    #[cfg(any(test, dev))]
    let auth_started = std::time::Instant::now();
    let settings = state.library.settings()?;
    let token = remote::access_token(&settings, &state.http)
        .await
        .map_err(|error| PlaybackIssue::classify(&error, PlaybackIssue::Auth))?
        .ok_or(PlaybackIssue::Auth)?;
    #[cfg(any(test, dev))]
    if r9_cloud_library::env::var_os("TRACE_LISTEN").is_some() {
        println!("listen sessionMs={:.1}", auth_started.elapsed().as_secs_f64() * 1000.);
    }
    // Only the production workspace can send its session to this dedicated media origin.
    let endpoint = if !remote::owner_pilot() && (settings.vps_auth_issuer.is_empty()
        || settings.vps_auth_issuer == "https://samplevault-api.r9clubradio.com")
    {
        url::Url::parse("https://cloud.r9clubradio.com/v1/playback-grants")?
    } else {
        remote::api_url(&settings, "/v1/playback-grants")?
    };
    let response = state
        .http
        .post(endpoint)
        .bearer_auth(token)
        .json(&serde_json::json!({"sample_id":id}))
        .timeout(std::time::Duration::from_secs(if settings.vps_auth_issuer.is_empty() { 30 } else { 8 }))
        .send()
        .await
        .map_err(|_| PlaybackIssue::Network)?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        // Preserve rollback compatibility with v1 media servers. Authorization failures
        // never fall back; the legacy API applies the same active/publication policy.
        return remote::request(
            state,
            "POST",
            "/v1/playback-grants",
            Some(serde_json::json!({"sample_id":id})),
        )
        .await;
    }
    remote::response(response).await
}

async fn initial_request(state: &State, id: &str) -> Result<(serde_json::Value, Option<reqwest::Response>)> {
    if remote::owner_pilot() {
        let settings = state.library.settings()?;
        let token = remote::access_token(&settings, &state.http).await
            .map_err(|error| PlaybackIssue::classify(&error, PlaybackIssue::Auth))?
            .ok_or(PlaybackIssue::Auth)?;
        // The five-second interaction limit applies to first audio, not to
        // draining an entire range while playback is already advancing.
        let response = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            let request = || state.http.post("http://127.0.0.1:18788/v1/playback-start")
                .bearer_auth(&token).json(&serde_json::json!({"sample_id":id}))
                .timeout(std::time::Duration::from_secs(20)).send();
            let response = request().await?;
            if matches!(response.status().as_u16(), 429 | 502 | 503 | 504) {
                drop(response);
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                request().await
            } else { Ok(response) }
        }).await.map_err(|_| PlaybackIssue::Network)?.map_err(|_| PlaybackIssue::Network)?;
        if response.status() != reqwest::StatusCode::NOT_FOUND {
            if !response.status().is_success() { return Ok((remote::response(response).await?, None)); }
            ensure!(response.status() == reqwest::StatusCode::PARTIAL_CONTENT, "Invalid playback response status");
            let raw = response.headers().get("x-r9-playback").or_else(|| response.headers().get("x-samplevault-playback")).context("Playback metadata missing")?;
            ensure!(raw.as_bytes().len() <= 12 * 1024, "Playback metadata too large");
            let grant = serde_json::from_slice(raw.as_bytes())?;
            return Ok((grant, Some(response)));
        }
    }
    Ok((playback_grant(state, id).await?, None))
}
impl ListenSource {
    pub async fn open(state: State, id: String, cancel: Arc<AtomicBool>) -> Result<Self> {
        let entry = warm_slot().lock().await.take();
        if let Some(mut entry) = entry {
            if entry.id == id && entry.created.elapsed().as_secs() < 15 {
                let result = tokio::select! {
                    result = &mut entry.task => Some(result),
                    _ = cancelled(&cancel) => None,
                };
                if let Some(Ok(Ok(mut source))) = result {
                    // Keep the warmed transport alive after the entry guard drops.
                    entry.cancel = Arc::new(AtomicBool::new(false));
                    let transport_cancel = source.cancel.clone();
                    let playback_cancel = cancel.clone();
                    tokio::spawn(async move {
                        cancelled(&playback_cancel).await;
                        transport_cancel.store(true, Ordering::Release);
                    });
                    source.cancel = cancel;
                    return Ok(source);
                }
            }
        }
        ensure!(!cancel.load(Ordering::Acquire), "Playback cancelled");
        Self::open_cold(state, id, cancel).await
    }
    async fn open_cold(state: State, id: String, cancel: Arc<AtomicBool>) -> Result<Self> {
        let began = std::time::Instant::now();
        let (grant, first) = tokio::select! {
            grant = initial_request(&state, &id) => grant?,
            _ = cancelled(&cancel) => anyhow::bail!("Playback cancelled"),
        };
        #[cfg(any(test, dev))]
        if r9_cloud_library::env::var_os("TRACE_LISTEN").is_some() {
            println!(
                "grantMs={:.1} accessMs={:?} sourceMs={:?}",
                began.elapsed().as_secs_f64() * 1000.,
                grant["timing"]["accessMs"].as_f64(),
                grant["timing"]["sourceMs"].as_f64(),
            );
        }
        let url = Self::validate(grant["url"].as_str().context("Missing media URL")?)?;
        ensure!(
            url.path() == format!("/v1/stream/{id}"),
            "Wrong media sample"
        );
        let size = grant["bytes"].as_u64().context("Missing source size")?;
        ensure!(size > 0, "Empty audio source");
        let mut source = Self {
            state,
            id,
            url,
            size,
            codec_start: grant["codecStart"].as_u64(),
            position: 0,
            page: None,
            ahead: None,
            recent: VecDeque::new(),
            seek: None,
            seek_page: false,
            expires: grant["expiresAt"].as_i64().unwrap_or(0),
            version: grant["version"].as_str().unwrap_or("").into(),
            cancel,
            read_issue: Default::default(),
            runtime: tokio::runtime::Handle::current(),
        };
        if let Some(response) = first {
            let (_, end) = page_bounds(0, size);
            let page = Page::new(0, end);
            let shared = page.shared.clone();
            let stopped = page.stopped.clone();
            let cancel = source.cancel.clone();
            let client = source.state.http.clone();
            let url = source.url.clone();
            source.runtime.spawn(async move {
                let result = receive_page(response, size, 0, end, shared.clone(), stopped.clone(), cancel.clone(), began).await;
                let result = if matches!(result.as_ref().err().and_then(|e| e.downcast_ref::<PlaybackIssue>()), Some(PlaybackIssue::Network))
                    && !stopped.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                    let next = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bytes.len() as u64;
                    if next <= end { fetch_range(&client, &url, size, next, end, shared.clone(), stopped, cancel).await } else { Ok(()) }
                } else { result };
                shared.finish(result.err().map(|e| PlaybackIssue::classify(&e, PlaybackIssue::Service)));
            });
            source.page = Some(page);
        }
        Ok(source)
    }
    pub(crate) fn set_seek(&mut self, latest: Arc<AtomicU64>, generation: u64) {
        self.seek = Some((latest, generation));
        self.seek_page = generation != 0;
        if generation != 0 {
            if let Some(ahead) = self.ahead.take() { self.keep(ahead); }
        }
        *self.read_issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
    pub fn codec_start(&self) -> Option<u64> {
        self.codec_start
    }
    // Some demuxers discard the underlying I/O error during probing.
    pub fn read_issue(&self) -> Arc<Mutex<Option<PlaybackIssue>>> {
        self.read_issue.clone()
    }
    fn validate(value: &str) -> Result<url::Url> {
        let u = url::Url::parse(value)?;
        ensure!(
            remote::valid_media_origin(&u)
                && u.username().is_empty()
                && u.password().is_none()
                && u.path().starts_with("/v1/stream/")
                && u.fragment().is_none(),
            "Unexpected media origin"
        );
        Ok(u)
    }
    fn superseded(&self) -> bool {
        self.seek.as_ref().is_some_and(|(latest, generation)| latest.load(Ordering::Acquire) != *generation)
    }
    fn keep(&mut self, page: Page) {
        let valid = {
            let data = page.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            data.done && data.error.is_none() && data.bytes.len() == page.shared.expected
        };
        if valid {
            if self.recent.len() >= 6 {
                let evict = self.recent.iter().position(|cached| cached.start != 0).unwrap_or(0);
                self.recent.remove(evict);
            }
            self.recent.push_back(page);
        }
    }
    fn fill(&mut self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Acquire) && !self.superseded(), "Playback cancelled");
        if let Some(previous) = self.page.take() { self.keep(previous); }
        let contains = |page: &Page| (page.start..=page.end).contains(&self.position);
        if self.ahead.as_ref().is_some_and(contains) {
            self.page = self.ahead.take();
            return Ok(());
        }
        if let Some(previous) = self.ahead.take() { self.keep(previous); }
        if let Some(index) = self.recent.iter().position(|page| (page.start..=page.end).contains(&self.position)) {
            self.page = self.recent.remove(index);
            return Ok(());
        }
        if self.expires <= chrono::Utc::now().timestamp() + 15 {
            let g = self.runtime.block_on(async { tokio::select! {
                grant = playback_grant(&self.state, &self.id) => grant,
                _ = async { while !self.cancel.load(Ordering::Acquire) && !self.superseded() {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                } } => anyhow::bail!("Playback cancelled"),
            } })?;
            ensure!(
                g["version"].as_str() == Some(&self.version)
                    && g["bytes"].as_u64() == Some(self.size),
                "Source changed during playback"
            );
            self.url = Self::validate(g["url"].as_str().context("Missing media URL")?)?;
            ensure!(self.url.path() == format!("/v1/stream/{}", self.id), "Wrong media sample");
            self.expires = g["expiresAt"].as_i64().unwrap_or(0);
        }
        let bounds = page_bounds(self.position, self.size);
        let (start, end) = if std::mem::take(&mut self.seek_page) && self.position >= 256 * 1024 {
            let start = self.position;
            (start, (start + 128 * 1024 - 1).min(bounds.1))
        } else { bounds };
        self.page = Some(self.request_page(start, end));
        Ok(())
    }
    fn read_ahead(&mut self) {
        if self.ahead.is_some() { return; }
        if let Some(page) = &self.page {
            // Let the bootstrap or seek claim the link first. One parser read
            // of a header must not start a second megabyte transfer.
            let threshold = ((page.end - page.start + 1) / 4).min(32 * 1024);
            if self.position < page.start + threshold { return; }
            let next = page.end + 1;
            if next < self.size && !self.superseded() && self.expires > chrono::Utc::now().timestamp() + 15 {
                let (_, end) = page_bounds(next, self.size);
                self.ahead = self.recent.iter().position(|page| (page.start..=page.end).contains(&next))
                    .and_then(|i| self.recent.remove(i)).or_else(|| Some(self.request_page(next, end)));
            }
        }
    }
    fn request_page(&self, start: u64, end: u64) -> Page {
        let page = Page::new(start, end);
        let shared = page.shared.clone();
        let stopped = page.stopped.clone();
        let cancel = self.cancel.clone();
        let client = self.state.http.clone();
        let url = self.url.clone();
        let size = self.size;
        self.runtime.spawn(async move {
            let result = fetch_page(
                client,
                url,
                size,
                start,
                end,
                shared.clone(),
                stopped,
                cancel,
            )
            .await;
            shared.finish(result.err().map(|error| PlaybackIssue::classify(&error, PlaybackIssue::Service)));
        });
        page
    }
}
fn page_bounds(position: u64, size: u64) -> (u64, u64) {
    let boundary = 256 * 1024;
    let (base, width) = if position < boundary { (0, boundary) } else { (boundary, 1024 * 1024) };
    let start = base + (position - base) / width * width;
    (start, (start + width).min(size) - 1)
}
impl Read for ListenSource {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Acquire) || self.superseded() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                "Playback cancelled",
            ));
        }
        if out.is_empty() || self.position >= self.size {
            return Ok(0);
        }
        if self
            .page
            .as_ref()
            .is_none_or(|page| self.position < page.start || self.position > page.end)
        {
            self.fill().map_err(|error| {
                let issue = PlaybackIssue::classify(&error, PlaybackIssue::Service);
                *self.read_issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(issue);
                std::io::Error::other(issue)
            })?;
        }
        let Some(page) = self.page.as_ref() else {
            return Err(std::io::Error::other("audio page missing after fill"));
        };
        let n = page.read_at((self.position - page.start) as usize, out, &self.cancel, self.seek.as_ref().map(|(latest, generation)| (&**latest, *generation))).map_err(|error| {
            if let Some(issue) = error.get_ref().and_then(|error| error.downcast_ref::<PlaybackIssue>()) {
                *self.read_issue.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(*issue);
            }
            error
        })?;
        self.position += n as u64;
        if n > 0 {
            self.read_ahead();
        }
        Ok(n)
    }
}

impl Seek for ListenSource {
    fn seek(&mut self, p: SeekFrom) -> std::io::Result<u64> {
        let next = match p {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.size as i128 + n as i128,
            SeekFrom::Current(n) => self.position as i128 + n as i128,
        };
        if next < 0 || next > self.size as i128 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Invalid media seek",
            ));
        }
        self.position = next as u64;
        Ok(self.position)
    }
}
impl MediaSource for ListenSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.size)
    }
}

pub(crate) async fn cancelled(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Acquire) {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_boundaries_are_contiguous_and_bounded() {
        let size = 3 * 1024 * 1024 + 17;
        assert_eq!(page_bounds(0, size), (0, 256 * 1024 - 1));
        let mut position = 0;
        while position < size {
            let (start, end) = page_bounds(position, size);
            assert_eq!(start, position);
            assert!(end - start + 1 <= 1024 * 1024);
            assert_eq!(page_bounds(end, size), (start, end));
            position = end + 1;
        }
        assert_eq!(position, size);
    }
    #[test]
    fn newer_seek_interrupts_a_pending_range() {
        let page = Page::new(0, 4095);
        let generation = Arc::new(AtomicU64::new(1));
        let requested = generation.clone();
        let reader = std::thread::spawn(move || {
            page.read_at(0, &mut [0; 8], &AtomicBool::new(false), Some((&requested, 1)))
                .unwrap_err().kind()
        });
        generation.store(2, Ordering::Release);
        assert_eq!(reader.join().unwrap(), std::io::ErrorKind::ConnectionAborted);
    }
    #[tokio::test]
    async fn http_page_exposes_first_chunk_before_network_end() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (received, continue_body) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            socket.read(&mut request).await.unwrap();
            socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 8\r\nContent-Range: bytes 0-7/8\r\nConnection: close\r\n\r\nAAAA").await.unwrap();
            continue_body.await.unwrap();
            socket.write_all(b"BBBB").await.unwrap();
        });
        let page = Page::new(0, 7);
        let shared = page.shared.clone();
        let stopped = page.stopped.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker = tokio::spawn(async move {
            let result = fetch_page(
                remote::client(),
                format!("http://{address}/fixture").parse().unwrap(),
                8,
                0,
                7,
                shared.clone(),
                stopped,
                cancel,
            )
            .await;
            shared.finish(result.err().map(|error| PlaybackIssue::classify(&error, PlaybackIssue::Service)));
        });
        let reader = tokio::task::spawn_blocking(move || {
            let mut out = [0; 8];
            let cancel = AtomicBool::new(false);
            assert_eq!(page.read_at(0, &mut out, &cancel, None).unwrap(), 4);
            assert_eq!(&out[..4], b"AAAA");
            received.send(()).unwrap();
            assert_eq!(page.read_at(4, &mut out[4..], &cancel, None).unwrap(), 4);
            (page, out)
        });
        let (_page, out) = tokio::time::timeout(std::time::Duration::from_secs(3), reader)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&out, b"AAAABBBB");
        worker.await.unwrap();
        server.await.unwrap();
    }
    #[test]
    fn first_chunk_is_readable_before_the_requested_range_finishes() {
        let page = Page::new(0, 7);
        page.shared.push(&[1, 2, 3]).unwrap();
        let mut out = [0; 8];
        let cancel = AtomicBool::new(false);
        assert_eq!(page.read_at(0, &mut out, &cancel, None).unwrap(), 3);
        assert_eq!(&out[..3], &[1, 2, 3]);
        assert!(!page.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).done);
        page.shared.push(&[4, 5, 6, 7, 8]).unwrap();
        page.shared.finish(None);
        assert_eq!(page.read_at(3, &mut out, &cancel, None).unwrap(), 5);
        assert_eq!(&out[..5], &[4, 5, 6, 7, 8]);
        assert!(page.shared.push(&[9]).is_err());
    }

    #[tokio::test]
    async fn http_page_resumes_only_the_missing_bytes_after_disconnect() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut first, _) = listener.accept().await.unwrap();
            first.read(&mut [0; 4096]).await.unwrap();
            first.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 8\r\nContent-Range: bytes 0-7/8\r\nConnection: close\r\n\r\nABCD").await.unwrap();
            first.shutdown().await.unwrap();
            let (mut second, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            let n = second.read(&mut request).await.unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).to_ascii_lowercase().contains("range: bytes=4-7"));
            second.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\nContent-Range: bytes 4-7/8\r\nConnection: close\r\n\r\nEFGH").await.unwrap();
        });
        let page = Page::new(0, 7);
        tokio::time::timeout(std::time::Duration::from_secs(3), fetch_page(remote::client(), format!("http://{address}/fixture").parse().unwrap(),
            8, 0, 7, page.shared.clone(), page.stopped.clone(), Arc::new(AtomicBool::new(false)))).await.unwrap().unwrap();
        assert_eq!(page.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bytes, b"ABCDEFGH");
        server.await.unwrap();
    }
    #[test]
    fn cancellation_interrupts_a_decoder_waiting_for_the_network() {
        let page = Page::new(0, 7);
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let thread =
            std::thread::spawn(move || page.read_at(0, &mut [0; 8], &cancel, None).unwrap_err().kind());
        signal.store(true, Ordering::Release);
        assert_eq!(
            thread.join().unwrap(),
            std::io::ErrorKind::ConnectionAborted
        );
    }
    #[test]
    fn invalid_or_truncated_transport_is_never_silently_reported_as_eof() {
        let page = Page::new(0, 7);
        page.shared.finish(Some(PlaybackIssue::Service));
        assert!(page
            .read_at(0, &mut [0; 8], &AtomicBool::new(false), None)
            .is_err());
    }
}
