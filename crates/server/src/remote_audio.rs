//! Seekable, bounded HTTP Range source. Encoded originals stay off disk during preview.
use anyhow::{ensure, Context, Result};
use samplevault_library::audio::MediaSource;
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
pub(crate) type RangeCache = Arc<Mutex<VecDeque<(String, u64, Arc<Vec<u8>>)>>>;
const PAGE: u64 = 1024 * 1024;
const MAX_READ: u64 = 64 * 1024 * 1024;
pub(crate) struct RemoteAudio {
    client: reqwest::Client,
    runtime: tokio::runtime::Handle,
    url: String,
    token: String,
    size: u64,
    position: u64,
    page_start: u64,
    page: Arc<Vec<u8>>,
    shared: Option<(RangeCache, String)>,
    received: u64,
    started: Instant,
    read_limit: u64,
    deadline: Duration,
    page_size: u64,
    refresh: Option<crate::AppState>,
}
impl RemoteAudio {
    pub fn new(client: reqwest::Client, url: String, token: String, size: u64) -> Result<Self> {
        ensure!(
            size > 0 && size <= 512 * 1024 * 1024,
            "Drive audio/archive exceeds 512 MB"
        );
        Ok(Self {
            client,
            runtime: tokio::runtime::Handle::current(),
            url,
            token,
            size,
            position: 0,
            page_start: 0,
            page: Arc::new(vec![]),
            shared: None,
            received: 0,
            started: Instant::now(),
            read_limit: MAX_READ,
            deadline: Duration::from_secs(30),
            page_size: PAGE,
            refresh: None,
        })
    }
    pub fn header(state:&crate::AppState,file:&samplevault_library::cloud::DriveFile,token:String)->Result<Self>{
        let size=file.size.parse::<u64>()?;
        let mut source=Self::new(state.http.clone(),format!("{}/files/{}?alt=media&supportsAllDrives=true",state.sources.api(),file.id),token,size.min(512*1024*1024))?;
        source.size=size;Ok(source.for_index(state,file))
    }
    pub fn archive(
        state: &crate::AppState,
        file: &samplevault_library::cloud::DriveFile,
    ) -> Result<Self> {
        let size = file.size.parse::<u64>()?;
        ensure!(
            size > 0 && size <= 50 * 1024 * 1024 * 1024,
            "ZIP exceeds 50 GB"
        );
        let mut source = Self::new(
            state.http.clone(),
            format!(
                "{}/files/{}?alt=media&supportsAllDrives=true",
                state.sources.api(),
                file.id
            ),
            String::new(),
            size.min(512 * 1024 * 1024),
        )?;
        source.size = size;
        source.read_limit = 150 * 1024 * 1024 * 1024;
        source.deadline = Duration::from_secs(48 * 3600);
        source.page_size = 8 * 1024 * 1024;
        source.refresh = Some(state.clone());
        source.shared = Some((
            state.sources.archive_pages.clone(),
            format!(
                "{}:{}",
                file.id,
                samplevault_library::cloud::content_version(file)
            ),
        ));
        Ok(source)
    }
    pub fn for_listen_member(mut self)->Self {
        self.read_limit=2*1024*1024*1024+8*1024*1024;
        self.deadline=Duration::from_secs(300);self.page_size=1024*1024;self
    }
    pub fn for_progressive_member(mut self) -> Self {
        self.read_limit = 2 * 1024 * 1024 * 1024 + 8 * 1024 * 1024;
        self.deadline = Duration::from_secs(300);
        self.page_size = 256 * 1024;
        self.shared = None;
        self
    }
    pub fn for_delivery_member(mut self) -> Self {
        self.page_size = PAGE;
        self
    }
    pub fn for_original(mut self) -> Self {
        self.read_limit = 1024 * 1024 * 1024;
        self.deadline = Duration::from_secs(300);
        self
    }
    pub fn for_preview(mut self) -> Self {
        self.read_limit = MAX_READ;
        self.page_size = PAGE;
        self.deadline = Duration::from_secs(30);
        if let Some((_, key)) = &mut self.shared {
            key.push_str(":preview");
        }
        self
    }
    pub fn for_waveform(mut self, preview: bool) -> Self {
        self.read_limit = if preview { 10 * 1024 * 1024 } else { crate::waveforms::FULL_LIMIT + 8 * 1024 * 1024 };
        self.deadline = Duration::from_secs(if preview { 30 } else { 300 });
        self.page_size = PAGE;
        if let Some((_, key)) = &mut self.shared { key.push_str(":waveform"); }
        self
    }
    pub fn for_index(
        mut self,
        s: &crate::AppState,
        file: &samplevault_library::cloud::DriveFile,
    ) -> Self {
        // ZIP metadata seeks need small headers, not a megabyte per member.
        self.page_size = 64 * 1024;
        self.read_limit = MAX_READ;
        self.deadline = Duration::from_secs(120);
        self.shared = Some((
            s.sources.archive_pages.clone(),
            format!(
                "index:{}:{}",
                file.id,
                samplevault_library::cloud::content_version(file)
            ),
        ));
        self
    }
    fn load_page(&mut self) -> Result<()> {
        let start = self.position / self.page_size * self.page_size;
        if let Some((cache, key)) = &self.shared {
            let mut cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = cache.iter().position(|(k, p, _)| k == key && *p == start) {
                let entry = cache.remove(index).unwrap();
                self.page = entry.2.clone();
                self.page_start = start;
                cache.push_back(entry);
                return Ok(());
            }
        }
        let end = (start + self.page_size).min(self.size) - 1;
        let length = end - start + 1;
        ensure!(
            self.received + length <= self.read_limit,
            "Preview read budget exceeded; original was not downloaded"
        );
        let remaining = self
            .deadline
            .checked_sub(self.started.elapsed())
            .context("Preview timed out")?;
        let client = &self.client;
        let url = &self.url;
        let token = if let Some(state) = &self.refresh {
            self.runtime.block_on(state.sources.token(state))?
        } else {
            self.token.clone()
        };
        let expected = format!("bytes {start}-{end}/{}", self.size);
        let size = self.size;
        let bytes = self.runtime.block_on(async {
            let mut response = client
                .get(url)
                .bearer_auth(&token)
                .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
                .timeout(remaining)
                .send()
                .await?
                .error_for_status()?;
            if response.status() == reqwest::StatusCode::PARTIAL_CONTENT {
                ensure!(
                    response
                        .headers()
                        .get(reqwest::header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        == Some(expected.as_str()),
                    "Invalid preview Content-Range"
                );
            } else {
                ensure!(
                    start == 0
                        && size <= self.page_size
                        && response.status() == reqwest::StatusCode::OK,
                    "Drive ignored Range; refusing a full original download for preview"
                );
            }
            ensure!(
                response.content_length().is_none_or(|n| n == length),
                "Unexpected range length"
            );
            let mut bytes = Vec::with_capacity(length as usize);
            while let Some(chunk) = response.chunk().await? {
                ensure!(
                    bytes.len() + chunk.len() <= length as usize,
                    "Preview response exceeded requested range"
                );
                bytes.extend_from_slice(&chunk);
            }
            ensure!(bytes.len() == length as usize, "Incomplete preview range");
            Ok::<_, anyhow::Error>(bytes)
        })?;
        self.received += bytes.len() as u64;
        self.page_start = start;
        self.page = Arc::new(bytes);
        if let Some((cache, key)) = &self.shared {
            let mut cache = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.retain(|(k, p, _)| k != key || *p != start);
            cache.push_back((key.clone(), start, self.page.clone()));
            while cache.len() > 4 {
                cache.pop_front();
            }
        }
        Ok(())
    }
}
impl Read for RemoteAudio {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() || self.position >= self.size {
            return Ok(0);
        }
        if self.page.is_empty()
            || self.position < self.page_start
            || self.position >= self.page_start + self.page.len() as u64
        {
            self.load_page().map_err(std::io::Error::other)?;
        }
        let offset = (self.position - self.page_start) as usize;
        let length = buf.len().min(self.page.len() - offset);
        buf[..length].copy_from_slice(&self.page[offset..offset + length]);
        self.position += length as u64;
        Ok(length)
    }
}
impl Seek for RemoteAudio {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let position = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(n) => self.position as i128 + n as i128,
            SeekFrom::End(n) => self.size as i128 + n as i128,
        };
        if position < 0 || position > self.size as i128 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Seek outside source",
            ));
        }
        self.position = position as u64;
        Ok(self.position)
    }
}
impl MediaSource for RemoteAudio {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.size)
    }
}
