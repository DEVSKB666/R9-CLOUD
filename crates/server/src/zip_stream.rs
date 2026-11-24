//! One progressive, quota-reserved spool per requested archive member and version.
use crate::{
    error::{ApiError, ApiResult},
    source_delivery::StreamLocation,
    AppState,
};
use anyhow::{ensure, Result};
use axum::body::{Body, Bytes};
use samplevault_library::cloud::content_version;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom, Write},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    sync::{watch, OwnedSemaphorePermit, Semaphore},
};

const BLOCK: usize = 64 * 1024;
const TOTAL_KIB: usize = 4 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(2);
const RETAIN: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
struct Progress {
    bytes: u64,
    sha256: Option<String>,
    failed: bool,
}

pub(crate) struct Spool {
    file: tempfile::NamedTempFile,
    progress: watch::Sender<Progress>,
    _space: OwnedSemaphorePermit,
    caching: std::sync::atomic::AtomicBool,
}

type Spools = Mutex<HashMap<String, Arc<Spool>>>;

fn spools() -> &'static Spools {
    static SPOOLS: OnceLock<Spools> = OnceLock::new();
    SPOOLS.get_or_init(Default::default)
}

pub(crate) fn acquire(s: &AppState, id: &str, source: &StreamLocation, download: bool) -> ApiResult<Arc<Spool>> {
    let manifest = source.archive.clone();
    let key = spool_key(s, id, source);
    let mut entries = spools().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(spool) = entries
        .get(&key)
        .filter(|spool| !spool.progress.borrow().failed)
    {
        return Ok(spool.clone());
    }
    static SPACE: OnceLock<Arc<Semaphore>> = OnceLock::new();
    static PRODUCERS: OnceLock<Arc<Semaphore>> = OnceLock::new();
    let busy = || {
        ApiError(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "BUSY",
            "Archive streaming is temporarily busy".into(),
        )
    };
    let producer = PRODUCERS
        .get_or_init(|| Arc::new(Semaphore::new(3)))
        .clone()
        .try_acquire_owned()
        .map_err(|_| busy())?;
    let space = SPACE
        .get_or_init(|| Arc::new(Semaphore::new(TOTAL_KIB)))
        .clone()
        .try_acquire_many_owned(source.size.div_ceil(1024).try_into().map_err(|_| busy())?)
        .map_err(|_| busy())?;
    let root = s.config.cloud_data_dir.join("progressive-members");
    let library = &s.sources.catalog.library;
    std::fs::create_dir_all(&root).map_err(anyhow::Error::from)?;
    if root.is_symlink() {
        return Err(ApiError::config("Archive spool"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))
            .map_err(anyhow::Error::from)?;
    }
    library.ensure_space(&root, source.size)?;
    let file = tempfile::NamedTempFile::new_in(&root).map_err(anyhow::Error::from)?;
    let writer = file.reopen().map_err(anyhow::Error::from)?;
    let (progress, _) = watch::channel(Progress::default());
    let spool = Arc::new(Spool {
        file,
        progress,
        _space: space,
        caching: Default::default(),
    });
    entries.insert(key.clone(), spool.clone());

    let file = source.file.clone();
    let length = source.size;
    let state = s.clone();
    let active = spool.clone();
    tokio::spawn(async move {
        let active_for_decode = active.clone();
        let result = async {
            let mut remote = state
                .sources
                .range_source(&state, &file)
                .await?
                .for_progressive_member();
            let confirmed = file.clone();
            let sha256 = tokio::task::spawn_blocking(move || -> Result<String> {
                let mut writer = writer;
                if let Some(manifest) = manifest {
                    let start = samplevault_library::archive::data_start(
                        &mut remote,
                        &manifest,
                        file.size.parse()?,
                    )?;
                    if download { remote = remote.for_delivery_member(); }
                    remote.seek(SeekFrom::Start(start))?;
                    let input = remote.take(manifest.compressed);
                    let decoder: Box<dyn Read + Send> = match manifest.method {
                        0 => Box::new(input),
                        8 => Box::new(flate2::read::DeflateDecoder::new(input)),
                        _ => anyhow::bail!("Unsupported ZIP member"),
                    };
                    decode(
                        decoder,
                        &mut writer,
                        &active_for_decode,
                        length,
                        Some(manifest.crc),
                    )
                } else {
                    if download { remote = remote.for_delivery_member(); }
                    decode(remote, &mut writer, &active_for_decode, length, None)
                }
            })
            .await??;
            // Recheck the Drive version before releasing the final block or accepting a hash.
            state
                .sources
                .verify_file_version(&state, &confirmed)
                .await?;
            Ok::<_, anyhow::Error>(sha256)
        }
        .await;
        match result {
            Ok(sha256) => active.progress.send_modify(|progress| {
                progress.bytes =
                    std::fs::metadata(active.file.path()).map_or(progress.bytes, |meta| meta.len());
                progress.sha256 = Some(sha256);
            }),
            Err(_) => active
                .progress
                .send_modify(|progress| progress.failed = true),
        }
        drop(producer);
        if !active.progress.borrow().failed {
            tokio::time::sleep(RETAIN).await;
        }
        let mut entries = spools().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries
            .get(&key)
            .is_some_and(|entry| Arc::ptr_eq(entry, &active))
        {
            entries.remove(&key);
        }
    });
    Ok(spool)
}

fn decode(
    mut reader: impl Read,
    writer: &mut impl Write,
    spool: &Arc<Spool>,
    length: u64,
    checksum: Option<u32>,
) -> Result<String> {
    let mut total = 0u64;
    let mut crc = crc32fast::Hasher::new();
    let mut hash = Sha256::new();
    let mut buffer = [0u8; BLOCK];
    let mut idle = std::time::Instant::now();
    loop {
        // Registry and the two producer references keep the file alive between Range requests.
        if Arc::strong_count(spool) > 3 {
            idle = std::time::Instant::now();
        }
        ensure!(idle.elapsed() < IDLE, "Archive stream cancelled");
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total += count as u64;
        ensure!(
            total <= length,
            "Archive member exceeds its declared length"
        );
        crc.update(&buffer[..count]);
        hash.update(&buffer[..count]);
        writer.write_all(&buffer[..count])?;
        if total < length {
            spool
                .progress
                .send_modify(|progress| progress.bytes = total);
        }
    }
    ensure!(
        total == length && checksum.is_none_or(|checksum| crc.finalize() == checksum),
        "Archive CRC/length mismatch"
    );
    writer.flush()?;
    Ok(hex::encode(hash.finalize()))
}

impl Spool {
    pub(crate) fn cache_verified(self: Arc<Self>, s: AppState, key: String, size: u64) {
        use std::sync::atomic::Ordering;
        static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        let Ok(slot) = SLOTS.try_acquire() else { return; };
        if self.caching.swap(true, Ordering::AcqRel) { return; }
        tokio::spawn(async move {
            let _slot = slot;
            let handle = async {
                let mut progress = self.progress.subscribe();
                loop {
                    let status = progress.borrow().clone();
                    ensure!(!status.failed, "Source archive is invalid");
                    if status.sha256.is_some() && status.bytes == size { break; }
                    progress.changed().await?;
                }
                let file = tokio::fs::File::open(self.file.path()).await?;
                let content = reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(file));
                crate::pilot_media_cache::store(&s, crate::pilot_media_cache::Tier::Archive, key, size, content).await
            };
            let _ = tokio::time::timeout(Duration::from_secs(150), handle).await;
            self.caching.store(false, Ordering::Release);
        });
    }

    pub(crate) fn body(
        self: Arc<Self>,
        start: u64,
        end: u64,
        permits: Vec<OwnedSemaphorePermit>,
    ) -> Body {
        let stream = async_stream::try_stream! {
            let _permits = permits;
            let mut file = tokio::fs::File::open(self.file.path()).await?;
            file.seek(SeekFrom::Start(start)).await?;
            let mut progress = self.progress.subscribe();
            let mut offset = start;
            let mut buffer = vec![0u8; BLOCK];
            while offset <= end {
                let current = progress.borrow_and_update().clone();
                if current.failed {
                    Err(std::io::Error::other("Archive failed verification"))?;
                }
                if current.bytes <= offset {
                    tokio::time::timeout(Duration::from_secs(15), progress.changed())
                        .await.map_err(std::io::Error::other)?.map_err(std::io::Error::other)?;
                    continue;
                }
                let count = (current.bytes.min(end + 1) - offset).min(BLOCK as u64) as usize;
                file.read_exact(&mut buffer[..count]).await?;
                offset += count as u64;
                yield Bytes::copy_from_slice(&buffer[..count]);
            }
        };
        Body::from_stream(futures_util::StreamExt::map(
            stream,
            |chunk: Result<Bytes, std::io::Error>| chunk,
        ))
    }
}

fn spool_key(s: &AppState, id: &str, source: &StreamLocation) -> String {
    format!(
        "{}:{id}:{}",
        s.config.cloud_data_dir.display(),
        content_version(&source.file)
    )
}

pub(crate) fn checksum(s: &AppState, id: &str, source: &StreamLocation) -> Option<String> {
    let entries = spools().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let checksum = entries
        .get(&spool_key(s, id, source))?
        .progress
        .borrow()
        .sha256
        .clone();
    checksum
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    struct DelayedTail {
        wait: Option<std::sync::mpsc::Receiver<()>>,
        first: bool,
    }

    impl Read for DelayedTail {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.first {
                self.first = false;
                buffer.fill(4);
                return Ok(buffer.len());
            }
            if let Some(wait) = self.wait.take() {
                wait.recv().map_err(std::io::Error::other)?;
                buffer.fill(6);
                return Ok(buffer.len());
            }
            Ok(0)
        }
    }

    #[tokio::test]
    async fn progressive_range_is_available_before_archive_verification() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut writer = file.reopen().unwrap();
        let (progress, _) = watch::channel(Progress::default());
        let spool = Arc::new(Spool {
            file,
            progress,
            _space: Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap(),
            caching: Default::default(),
        });
        let (release, wait) = std::sync::mpsc::channel();
        let producer = spool.clone();
        let worker = tokio::task::spawn_blocking(move || {
            let reader = DelayedTail {
                wait: Some(wait),
                first: true,
            };
            let mut crc = crc32fast::Hasher::new();
            crc.update(&vec![4; BLOCK]);
            crc.update(&vec![6; BLOCK]);
            decode(
                reader,
                &mut writer,
                &producer,
                (BLOCK * 2) as u64,
                Some(crc.finalize()),
            )
        });
        let body = spool.clone().body(0, (BLOCK - 1) as u64, Vec::new());
        let bytes = tokio::time::timeout(Duration::from_secs(2), body.collect())
            .await
            .unwrap()
            .unwrap()
            .to_bytes();
        assert_eq!(bytes.as_ref(), vec![4; BLOCK]);
        assert!(!worker.is_finished());
        release.send(()).unwrap();
        assert!(worker.await.unwrap().is_ok());
    }
}
