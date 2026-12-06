//! On-demand Drive media: metadata never pins an original; preview never creates one.
use crate::{
    remote_audio::RemoteAudio,
    sources::{event_tx, Sources},
    AppState,
};
use anyhow::{ensure, Context, Result};
use samplevault_library::{
    audio::{self, MediaSource, ReadOnlySource},
    cloud::{content_version, DriveFile},
    daw::DawLayout,
    pack_layout::Layout,
    library::hash_file,
    Sample,
};
use serde_json::{json, Value};
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, Instant},
};
#[derive(Debug)]
pub(crate) struct PreviewPending;
impl std::fmt::Display for PreviewPending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("กำลังเตรียมตัวอย่างเสียงบนเซิร์ฟเวอร์ กรุณาลองอีกครั้งสักครู่")
    }
}
impl std::error::Error for PreviewPending {}

const PREVIEW_LIMIT: u64 = 256 * 1024 * 1024;

fn zip_member_with_original_subfolders<'a>(layout: &Layout, entry: &'a str) -> &'a str {
    let Some(wrapper) = layout.wrapper.split('/').next().filter(|name| {
        !name.is_empty() && !Layout::is_collection_folder(name)
    }) else { return entry; };
    entry.strip_prefix(wrapper).and_then(|path| path.strip_prefix('/')).unwrap_or(entry)
}
const STAGING_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
const STAGING_AGE: Duration = Duration::from_secs(15 * 60);
pub(crate) type Leases = Arc<Mutex<HashMap<PathBuf, usize>>>;
pub(crate) struct Lease {
    path: PathBuf,
    leases: Leases,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut leases = self.leases.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = leases.get_mut(&self.path) {
            *count -= 1;
            if *count == 0 {
                leases.remove(&self.path);
            }
        }
    }
}
struct Cleanup(PathBuf);
impl Cleanup {
    fn keep(mut self) {
        self.0 = PathBuf::new();
    }
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
#[derive(Clone)]
struct Location {
    file: DriveFile,
    entry: Option<String>,
    range: Option<ZipRange>,
    manifest: Option<samplevault_library::archive::ArchiveEntry>,
}
#[derive(Clone, serde::Deserialize)]
struct ZipRange {
    start: u64,
    compressed: u64,
    method: u16,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct StreamLocation { pub file:DriveFile,pub size:u64,pub offset:u64,pub local:Option<PathBuf>,#[serde(default)]pub codec_hint:String,#[serde(default, skip_serializing_if="Option::is_none")]pub archive:Option<samplevault_library::archive::ArchiveEntry> }
#[derive(Debug, Clone, Copy)]
pub(crate) enum SourceIssue {
    Missing,
    ArchiveNeedsIndex,
}
impl std::fmt::Display for SourceIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "The original file is missing from its source.",
            Self::ArchiveNeedsIndex => "This ZIP changed and needs to be indexed again.",
        })
    }
}
impl std::error::Error for SourceIssue {}
impl Sources {
    /// Read a sample's original bytes (loose file or ZIP member) for preview derivation.
    /// Returns the bytes and the original file extension.
    pub(crate) async fn original_bytes(&self, s: &AppState, id: &str) -> Result<(Vec<u8>, String)> {
        let location = self.location(s, id)?;
        let size = location.file.size.parse::<u64>()?;
        let length = location.manifest.as_ref().map_or(size, |m| m.bytes);
        ensure!(length <= crate::derive::MAX_ORIGINAL_BYTES, "Source exceeds preview derivation limit");
        let filename = location.entry.as_ref().unwrap_or(&location.file.name);
        let ext = audio::validate_audio_extension(Path::new(filename))?.to_owned();
        self.verify_location(s, &location).await?;
        let source = if location.file.zip() {
            self.range_source(s, &location.file).await?
        } else {
            RemoteAudio::header(s, &location.file, self.token(s).await?)?
        }.for_waveform(false);
        let member = location.manifest.clone();
        ensure!(location.entry.is_none() || member.is_some(), SourceIssue::ArchiveNeedsIndex);
        let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
            let mut source = source;
            let mut bytes = Vec::with_capacity(length.min(64 * 1024 * 1024) as usize);
            if let Some(member) = member {
                let start = samplevault_library::archive::data_start(&mut source, &member, size)?;
                source.seek(SeekFrom::Start(start))?;
                match member.method {
                    0 => { source.take(member.bytes).read_to_end(&mut bytes)?; }
                    8 => {
                        flate2::read::DeflateDecoder::new(source.take(member.compressed))
                            .take(member.bytes + 1)
                            .read_to_end(&mut bytes)?;
                    }
                    _ => anyhow::bail!("Unsupported ZIP compression"),
                }
                ensure!(bytes.len() as u64 == member.bytes && crc32fast::hash(&bytes) == member.crc,
                    "ZIP member did not match its index");
            } else {
                source.seek(SeekFrom::Start(0))?;
                source.take(size).read_to_end(&mut bytes)?;
                ensure!(bytes.len() as u64 == size, "Original was truncated");
            }
            Ok(bytes)
        }).await??;
        self.verify_location(s, &location).await?;
        Ok((bytes, ext))
    }
    pub(crate) async fn measure_waveform(&self, s: &AppState, id: &str) -> Result<crate::waveforms::Waveform> {
        use samplevault_library::stream_decode::{media_region, PacketDecoder};
        let location = self.location(s, id)?;
        let size = location.file.size.parse::<u64>()?;
        ensure!(location.manifest.as_ref().map_or(size, |m| m.bytes) <= crate::waveforms::FULL_LIMIT, "Source exceeds waveform analysis limit");
        let filename = location.entry.as_ref().unwrap_or(&location.file.name);
        let ext = audio::validate_audio_extension(Path::new(filename))?.to_owned();
        // A matching immutable checksum can replace the extra metadata round trips.
        if location.entry.is_none() && (1..=8*1024*1024).contains(&size)
            && samplevault_library::cloud::valid_sha(&location.file.sha256_checksum)
        {
            let response=s.http.get(format!("{}/files/{}",self.api(),location.file.id))
                .query(&[("alt","media"),("supportsAllDrives","true")])
                .header(axum::http::header::RANGE,format!("bytes=0-{}",size-1))
                .bearer_auth(self.token(s).await?).timeout(Duration::from_secs(25))
                .send().await.map_err(|error|error.without_url())?.error_for_status().map_err(|error|error.without_url())?;
            let bytes=crate::sampledrive::bounded_body(response,size as usize).await?;
            let hash=location.file.sha256_checksum;
            return tokio::task::spawn_blocking(move||{
                ensure!(bytes.len() as u64==size && hex::encode(Sha256::digest(&bytes))==hash,"Waveform source checksum changed");
                crate::waveforms::measure(PacketDecoder::new(Box::new(std::io::Cursor::new(bytes)),&ext)?)
            }).await?;
        }
        self.verify_location(s, &location).await?;
        let source = if location.file.zip() {
            self.range_source(s, &location.file).await?
        } else {
            RemoteAudio::header(s, &location.file, self.token(s).await?)?
        }.for_waveform(false);
        let member = location.manifest.clone();
        ensure!(location.entry.is_none() || member.is_some(), SourceIssue::ArchiveNeedsIndex);
        let waveform = tokio::task::spawn_blocking(move || {
            let mut source = source;
            let input: Box<dyn MediaSource> = if let Some(member) = member {
                let start = samplevault_library::archive::data_start(&mut source, &member, size)?;
                match member.method {
                    0 => media_region(Box::new(source), start, member.bytes)?,
                    8 => {
                        source.seek(SeekFrom::Start(start))?;
                        let decoder = flate2::read::DeflateDecoder::new(source.take(member.compressed));
                        // A small WAV can use the same verified, seekable input as
                        // a loose file, which also handles malformed metadata chunks.
                        if ext.eq_ignore_ascii_case("wav") && member.bytes <= 256 * 1024 {
                            let mut bytes = Vec::with_capacity(member.bytes as usize);
                            decoder.take(member.bytes + 1).read_to_end(&mut bytes)?;
                            ensure!(bytes.len() as u64 == member.bytes && crc32fast::hash(&bytes) == member.crc,
                                "ZIP member did not match its index");
                            Box::new(std::io::Cursor::new(bytes))
                        } else {
                            Box::new(ReadOnlySource::new(decoder))
                        }
                    }
                    _ => anyhow::bail!("Unsupported ZIP compression"),
                }
            } else {
                Box::new(source)
            };
            crate::waveforms::measure(PacketDecoder::new(input, &ext)?)
        }).await??;
        self.verify_location(s, &location).await?;
        Ok(waveform)
    }
    pub(crate) async fn codec_start(&self,s:&AppState,location:&StreamLocation)->Result<Option<u64>>{
        if location.codec_hint!="mp3"{return Ok(None);}
        let source:Box<dyn samplevault_library::audio::MediaSource>=if let Some(path)=&location.local{Box::new(std::fs::File::open(path)?)}else{
            Box::new(RemoteAudio::header(s,&location.file,self.token(s).await?)?)
        };
        let offset=location.offset;let bytes=location.size;
        tokio::task::spawn_blocking(move||{
            let mut member=samplevault_library::stream_decode::media_region(source,offset,bytes)?;
            samplevault_library::stream_decode::leading_audio_start(&mut *member).map(Some)
        }).await?
    }
    pub(crate) async fn daw_layout(
        &self, state: &AppState, root_id: &str, file_id: &str, source: &Value,
        pack: &str, folder: &str, filename: &str,
    ) -> Result<DawLayout> {
        // Virtual and previously extracted members both keep the original relative entry.
        let origin = if source["entry"].is_string() { None } else {
            crate::drive_extract::origin(state, file_id).await?
        };
        let entry = source["entry"].as_str()
            .or_else(|| origin.as_ref().and_then(|v| v["entryPath"].as_str()));
        if let Some(entry) = entry {
            let archive_id = origin.as_ref().and_then(|v| v["zipFileId"].as_str()).unwrap_or(file_id);
            let original = entry.rsplit('/').next().context("Missing original ZIP name")?;
            let Ok((root, zip, _)) = self.catalog.resource(archive_id) else {
                return Ok(DawLayout::from_catalog(pack, folder, original));
            };
            ensure!(root.id == root_id, "Original archive is outside its indexed source");
            let stored = self.catalog.library.get_value(&format!(
                "zip-layout-v4:{}:{}:{}", root.id, zip.id, content_version(&zip)))?;
            let layout = stored.and_then(|value| serde_json::from_str::<Layout>(&value).ok());
            let Some(layout) = layout else {
                return Ok(DawLayout::from_catalog(pack, folder, original));
            };
            let normalized = layout.normalized_path(entry);
            let single_member = zip_member_with_original_subfolders(&layout, entry);
            if let Some(parent) = crate::pack_registry::archive_parent(&self.catalog, &root, &zip, &layout)? {
                return Ok(DawLayout::from_catalog(&parent.title, &parent.member_folder(single_member), original));
            }
            let (title, member) = if layout.groups().len() > 1 {
                let group = layout.group(entry).context("Missing source ZIP pack folder")?;
                let title = group.folder.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or(&group.name);
                let member = normalized.strip_prefix(&group.folder)
                    .and_then(|path| path.strip_prefix('/')).unwrap_or(normalized);
                (title, member)
            } else {
                let title = Path::new(&zip.name).file_stem().and_then(|name| name.to_str()).unwrap_or(&zip.name);
                let wrapper = layout.wrapper.split('/').next().filter(|name| {
                    !name.is_empty() && !Layout::is_collection_folder(name)
                        && samplevault_library::taxonomy::words(name) == samplevault_library::taxonomy::words(title)
                });
                (wrapper.unwrap_or(title), single_member)
            };
            let relative_folder = member.rsplit_once('/').map(|(folder, _)| folder).unwrap_or("");
            return Ok(DawLayout::from_catalog(title, relative_folder, original));
        }
        if let Ok((root, file, _)) = self.catalog.resource(file_id) {
            ensure!(root.id == root_id, "Original file is outside its indexed source");
            for id in &file.parents {
                if let Some(context) = self.catalog.context(&root, id)? {
                    if id == &root.id {
                        return Ok(DawLayout::from_catalog(&root.name, "", &file.name));
                    }
                    if let Some(relative) = context.path.strip_prefix(&format!("{}/", root.name)) {
                        let relative = relative.strip_prefix("SampleVault Packs/").unwrap_or(relative);
                        let (pack_name, rest) = relative.split_once('/').unwrap_or((relative, ""));
                        return Ok(DawLayout::from_catalog(pack_name, rest, &file.name));
                    }
                }
            }
            return Ok(DawLayout::from_catalog(pack, folder, &file.name));
        }
        Ok(DawLayout::from_catalog(pack, folder, filename))
    }

    pub(crate) async fn stream_source(&self,s:&AppState,id:&str)->Result<StreamLocation> {
        let location=self.location(s,id)?;
        if s.config.vps_auth.is_none() { self.verify_location(s,&location).await?; }
        let codec_hint=std::path::Path::new(location.entry.as_deref().unwrap_or(&location.file.name)).extension().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
        let size=location.file.size.parse::<u64>()?;
        ensure!(size>0,"Empty source");
        if location.entry.is_none(){return Ok(StreamLocation{file:location.file,size,offset:0,local:None,codec_hint,archive:None});}
        let manifest=location.manifest.context(SourceIssue::ArchiveNeedsIndex)?;
        ensure!(manifest.bytes>0 && manifest.bytes<=2*1024*1024*1024,"ZIP member exceeds 2 GiB streaming preparation limit");
        if s.config.vps_auth.is_some() && manifest.method == 8 {
            return Ok(StreamLocation { file: location.file, size: manifest.bytes, offset: 0, local: None, codec_hint, archive: Some(manifest) });
        }
        let mut source=self.range_source(s,&location.file).await?.for_index(s,&location.file);
        if manifest.method==0 {
            let bytes=manifest.bytes;
            ensure!(manifest.compressed==bytes,"Invalid stored ZIP member size");
            let entry = manifest.clone();
            let start=tokio::task::spawn_blocking(move||samplevault_library::archive::data_start(&mut source,&entry,size)).await??;
            return Ok(StreamLocation{file:location.file,size:bytes,offset:start,local:None,codec_hint,archive:s.config.vps_auth.as_ref().map(|_| manifest)});
        }
        ensure!(manifest.method==8,"Unsupported ZIP compression");
        let mut source=source.for_listen_member();
        let root=self.catalog.library.config.data_dir.join("stream-zip-temp");
        let identity=hex::encode(Sha256::digest(format!("{id}:{}",content_version(&location.file)).as_bytes()));
        let target=root.join(format!("{identity}.audio"));
        fs::create_dir_all(&root)?;ensure!(!root.is_symlink()&&!target.is_symlink(),"Unsafe streaming temp directory");
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;fs::set_permissions(&root,fs::Permissions::from_mode(0o700))?;}
        if target.is_file(){return Ok(StreamLocation{file:location.file,size:manifest.bytes,offset:0,local:Some(target),codec_hint,archive:None});}

        let lock=fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(root.join(".prepare.lock"))?;
        let deadline=Instant::now();
        loop {match fs2::FileExt::try_lock_exclusive(&lock){Ok(())=>break,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{ensure!(deadline.elapsed()<Duration::from_secs(300),"Archive preparation busy");tokio::time::sleep(Duration::from_millis(100)).await;},Err(e)=>return Err(e.into())}}
        let bytes=manifest.bytes;
        if !target.is_file(){
            let output=target.clone();let library=self.catalog.library.clone();
            tokio::task::spawn_blocking(move||->Result<()>{
                let _lock=lock;
                let mut files=vec![];let mut total=0;
                for e in fs::read_dir(&root)?{let e=e?;if !e.file_type()?.is_file()||e.file_name()==".prepare.lock"{continue;}
        if e.path().extension().is_some_and(|e|e=="part"){fs::remove_file(e.path())?;continue;}let m=e.metadata()?;total+=m.len();files.push((m.modified().unwrap_or(SystemTime::UNIX_EPOCH),e.path(),m.len()));}
                files.sort_by_key(|e|e.0);
                for (_,path,len) in files {if total+bytes<=4*1024*1024*1024{break;}let f=fs::OpenOptions::new().read(true).write(true).open(&path)?;if fs2::FileExt::try_lock_exclusive(&f).is_ok(){fs::remove_file(&path)?;total-=len;}}
                ensure!(total+bytes<=4*1024*1024*1024,"Archive temporary quota occupied by active streams");
                library.ensure_space(&root,bytes)?;
                let start=samplevault_library::archive::data_start(&mut source,&manifest,size)?;source.seek(SeekFrom::Start(start))?;
                let mut decoder=flate2::read::DeflateDecoder::new(source.take(manifest.compressed));
                let part=output.with_extension(format!("{}.part",uuid::Uuid::new_v4()));let _cleanup=Cleanup(part.clone());
                let mut options=fs::OpenOptions::new();options.create_new(true).write(true);
                #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
                let mut out=options.open(&part)?;
                let mut crc=crc32fast::Hasher::new();let mut copied=0;let mut buffer=[0;65536];
                loop {let n=decoder.read(&mut buffer)?;if n==0{break;}copied+=n as u64;ensure!(copied<=bytes,"ZIP member expanded beyond declared size");crc.update(&buffer[..n]);std::io::Write::write_all(&mut out,&buffer[..n])?;}
                ensure!(copied==bytes&&crc.finalize()==manifest.crc,"ZIP CRC/length verification failed");out.sync_all()?;fs::rename(part,output)?;Ok(())
            }).await??;
        }
        Ok(StreamLocation{file:location.file,size:bytes,offset:0,local:Some(target),codec_hint,archive:None})
    }
    pub(crate) fn staging_dir(&self) -> Result<PathBuf> {
        let path = self
            .catalog
            .library
            .config
            .data_dir
            .join("delivery-staging");
        fs::create_dir_all(&path)?;
        ensure!(
            !path.is_symlink()
                && path
                    .canonicalize()?
                    .starts_with(&self.catalog.library.config.data_dir),
            "Invalid staging directory"
        );
        Ok(path)
    }
    pub(crate) fn lease(&self, path: &Path) -> Lease {
        *self
            .leases
            .lock()
            .unwrap()
            .entry(path.to_owned())
            .or_default() += 1;
        Lease {
            path: path.to_owned(),
            leases: self.leases.clone(),
        }
    }
    pub(crate) fn storage_usage(&self) -> Result<Value> {
        let size = |root: PathBuf| -> Result<u64> {
            let mut total = 0;
            for e in fs::read_dir(root)? {
                let e = e?;
                if e.file_type()?.is_file() {
                    total += e.metadata()?.len();
                }
            }
            Ok(total)
        };
        Ok(
            json!({"policy":"on-demand", "previewBytes":size(self.catalog.library.cache_dir())?,"stagingBytes":size(self.staging_dir()?)?,"previewLimitBytes":PREVIEW_LIMIT,"stagingLimitBytes":STAGING_LIMIT,"freeBytes":fs2::available_space(&self.catalog.library.config.data_dir)?}),
        )
    }
    fn prune(
        &self,
        directory: &Path,
        limit: u64,
        incoming: u64,
        ttl: Option<Duration>,
        preserve: Option<&Path>,
    ) -> Result<()> {
        ensure!(
            !directory.is_symlink()
                && directory
                    .canonicalize()?
                    .starts_with(&self.catalog.library.config.data_dir),
            "Cache escaped backend storage"
        );
        let mut files = vec![];
        let mut total = 0;
        for e in fs::read_dir(directory)? {
            let e = e?;
            if !e.file_type()?.is_file() {
                continue;
            }
            let path = e.path();
            let meta = e.metadata()?;
            total += meta.len();
            files.push((
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                path,
                meta.len(),
            ));
        }
        files.sort_by_key(|f| f.0);
        for (modified, path, size) in files {
            let expired = ttl.is_some_and(|t| modified.elapsed().unwrap_or_default() >= t);
            if !expired && total.saturating_add(incoming) <= limit {
                continue;
            }
            if preserve == Some(path.as_path()) || self.leases.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&path) {
                continue;
            }
            fs::remove_file(path)?;
            total = total.saturating_sub(size);
        }
        ensure!(
            total.saturating_add(incoming) <= limit,
            "Temporary media limit reached; wait for active transfers"
        );
        if incoming > 0 {
            self.catalog.library.ensure_space(directory, incoming)?;
        }
        Ok(())
    }
    pub(crate) fn reserve_raw(&self, path: &Path, total: u64) -> Result<()> {
        let received = fs::metadata(path).map(|m| m.len()).unwrap_or(0).min(total);
        self.prune(
            &self.staging_dir()?,
            STAGING_LIMIT,
            total - received,
            Some(STAGING_AGE),
            Some(path),
        )
    }
    pub(crate) fn maintain_media(&self) -> Result<()> {
        self.prune(
            &self.staging_dir()?,
            STAGING_LIMIT,
            0,
            Some(STAGING_AGE),
            None,
        )?;
        self.prune(
            &self.catalog.library.cache_dir(),
            PREVIEW_LIMIT,
            0,
            None,
            None,
        )
    }
    pub(crate) async fn migrate_on_demand(&self, s: &AppState) -> Result<()> {
        sqlx::query("UPDATE source_jobs SET state='cancelled',error='Replaced by on-demand media policy' WHERE kind='audio' AND state IN ('queued','retry','running')").execute(&s.db).await?;
        if self
            .catalog
            .library
            .get_value("on_demand_policy")?
            .as_deref()
            != Some("1")
        {
            // Only service-owned generated originals. Customer vaults and selected external roots are untouched.
            let managed = self.catalog.library.config.music_dir.canonicalize()?;
            let db = self.catalog.library.connect()?;
            let rows = {
                let mut st=db.prepare("SELECT p.path FROM prepared p JOIN samples s ON s.id=p.sample_id WHERE json_extract(s.payload,'$.source')='cloud'")?;
                let values = st
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                values
            };
            for raw in rows {
                let path = PathBuf::from(raw);
                if path.is_file()
                    && !path.is_symlink()
                    && path.canonicalize()?.starts_with(&managed)
                {
                    fs::remove_file(path)?;
                }
            }
            db.execute("DELETE FROM prepared WHERE sample_id IN(SELECT id FROM samples WHERE json_extract(payload,'$.source')='cloud')",[])?;
            db.execute("UPDATE samples SET source_path='',vault_path=NULL WHERE json_extract(payload,'$.source')='cloud'",[])?;
            sqlx::query("UPDATE source_assets SET cache_path=''")
                .execute(&s.db)
                .await?;
            self.catalog.library.connect()?.execute(
                "UPDATE drive_watches SET initialized=0 WHERE removed=0 AND enabled=1",
                [],
            )?;
            let old_incoming = managed.join("Library/.incoming");
            if old_incoming.is_dir()
                && !old_incoming.is_symlink()
                && old_incoming.canonicalize()?.starts_with(&managed)
            {
                for entry in fs::read_dir(old_incoming)? {
                    let entry = entry?;
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if entry.file_type()?.is_file()
                        && name
                            .strip_suffix(".part")
                            .is_some_and(samplevault_library::cloud::valid_sha)
                    {
                        fs::remove_file(entry.path())?;
                    }
                }
            }
            self.catalog.library.set_value("on_demand_policy", "1")?;
        }
        self.maintain_media()
    }
    fn location(&self, s: &AppState, id: &str) -> Result<Location> {
        if let Some((root, file)) = self.catalog.sample_source(id)? {
            ensure!(root.enabled, SourceIssue::Missing);
            return Ok(Location {
                file,
                entry: None,
                range: None,
                manifest: None,
            });
        }
        // ZIP entries keep the archive identity + exact safe entry name, never an extracted original.
        let db = self.catalog.library.connect()?;
        let payload: String = db
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                [format!("zip-location:{id}")],
                |r| r.get(0),
            )
            .optional()?
            .context(SourceIssue::Missing)?;
        let payload: Value = serde_json::from_str(&payload)?;
        let (root, file, _) = self
            .catalog
            .resource(payload["archive"].as_str().context(SourceIssue::ArchiveNeedsIndex)?)
            .context(SourceIssue::ArchiveNeedsIndex)?;
        ensure!(root.enabled, SourceIssue::Missing);
        ensure!(
            payload["archiveVersion"].as_str() == Some(content_version(&file).as_str()),
            SourceIssue::ArchiveNeedsIndex
        );
        let _ = s;
        Ok(Location {
            file,
            manifest: payload
                .get("manifest")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?,
            range: payload
                .get("range")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?,
            entry: Some(
                payload["entry"]
                    .as_str()
                    .context("Missing archive member")?
                    .into(),
            ),
        })
    }
    async fn verify_location(&self, s: &AppState, location: &Location) -> Result<()> {
        self.verify_file_version(s, &location.file).await
    }
    pub(crate) async fn verify_file_version(&self, s: &AppState, file: &DriveFile) -> Result<()> {
        let current: DriveFile = serde_json::from_value(
            self.get(
                s,
                &format!("files/{}", file.id),
                &[
                    ("fields", super::sources::FIELDS.into()),
                    ("supportsAllDrives", "true".into()),
                ],
            )
            .await
            .map_err(|error| {
                if error.downcast_ref::<reqwest::Error>().and_then(reqwest::Error::status)
                    == Some(reqwest::StatusCode::NOT_FOUND)
                {
                    SourceIssue::Missing.into()
                } else {
                    error
                }
            })?,
        )?;
        ensure!(
            !current.trashed && content_version(&current) == content_version(file),
            "Drive content changed; sync before retrying"
        );
        Ok(())
    }
    pub(crate) async fn range_source(&self, s: &AppState, file: &DriveFile) -> Result<RemoteAudio> {
        if file.zip() {
            return Ok(RemoteAudio::archive(s, file)?.for_preview());
        }
        RemoteAudio::new(
            s.http.clone(),
            format!(
                "{}/files/{}?alt=media&supportsAllDrives=true",
                self.api(),
                file.id
            ),
            self.token(s).await?,
            file.size.parse()?,
        )
    }
    fn preview_key(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut keys = self.preview_keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        keys.retain(|_, key| key.strong_count() > 0);
        let key = keys
            .get(id)
            .and_then(std::sync::Weak::upgrade)
            .unwrap_or_else(|| Arc::new(tokio::sync::Mutex::new(())));
        keys.insert(id.to_owned(), Arc::downgrade(&key));
        key
    }
    pub(crate) async fn asset_on_demand(&self, s: &AppState, id: &str) -> Result<PathBuf> {
        let _guard = self.download.lock().await;
        let key = self.preview_key(id);
        let _same_sample = key.lock().await;
        // Retained older local fixtures/assets can be read, but are never created by scan/preview.
        if let Ok(path) = self.catalog.library.resolve_audio(id) {
            return Ok(path);
        }
        let location = self.location(s, id)?;
        self.verify_location(s, &location).await?;
        let sample = self.catalog.library.record(id)?.sample;
        let ext = audio::validate_audio_extension(Path::new(&sample.filename))?;
        let target = self.staging_dir()?.join(format!("{id}.{ext}"));
        if target.is_file() && !target.is_symlink() {
            let expected = sqlx::query("SELECT sha256 FROM samples WHERE id=$1")
                .bind(id)
                .fetch_one(&s.db)
                .await?
                .try_get::<String, _>("sha256")?;
            let candidate = target.clone();
            let actual = tokio::task::spawn_blocking(move || hash_file(&candidate)).await??;
            if samplevault_library::cloud::valid_sha(&expected) && actual == expected {
                fs::File::open(&target)?.set_modified(SystemTime::now())?;
                return Ok(target);
            }
            fs::remove_file(&target)?;
        }
        let path = if let Some(entry) = location.entry.clone() {
            self.prune(
                &self.staging_dir()?,
                STAGING_LIMIT,
                sample.bytes,
                Some(STAGING_AGE),
                None,
            )?;
            let source = self.range_source(s, &location.file).await?.for_original();
            let path = self.staging_dir()?.join(format!("{id}.part"));
            let output = path.clone();
            let manifest = location.manifest.clone();
            let archive_size = location.file.size.parse::<u64>()?;
            tokio::task::spawn_blocking(move || -> Result<()> {
                let cleanup = Cleanup(output.clone());
                if let Some(manifest) = manifest {
                    let mut source = source;
                    let start = samplevault_library::archive::data_start(
                        &mut source,
                        &manifest,
                        archive_size,
                    )?;
                    source.seek(SeekFrom::Start(start))?;
                    let mut decoder: Box<dyn Read> = match manifest.method {
                        0 => Box::new(source.take(manifest.compressed)),
                        8 => Box::new(flate2::read::DeflateDecoder::new(
                            source.take(manifest.compressed),
                        )),
                        _ => anyhow::bail!("Unsupported ZIP compression"),
                    };
                    ensure!(!output.is_symlink(), "Unsafe ZIP staging path");
                    if output.exists() {
                        fs::remove_file(&output)?;
                    }
                    let mut out = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&output)?;
                    let mut crc = crc32fast::Hasher::new();
                    let mut bytes = 0;
                    let mut buffer = [0; 65536];
                    loop {
                        let n = decoder.read(&mut buffer)?;
                        if n == 0 {
                            break;
                        }
                        bytes += n as u64;
                        ensure!(bytes <= manifest.bytes, "ZIP entry exceeded declared size");
                        crc.update(&buffer[..n]);
                        std::io::Write::write_all(&mut out, &buffer[..n])?;
                    }
                    ensure!(
                        bytes == manifest.bytes && crc.finalize() == manifest.crc,
                        "ZIP CRC/length verification failed"
                    );
                    out.sync_all()?;
                    cleanup.keep();
                    return Ok(());
                }
                let mut archive = zip::ZipArchive::new(source)?;
                let indices = samplevault_library::archive::safe_audio_indices(
                    &mut archive,
                    1024 * 1024 * 1024,
                )?;
                let selected = indices
                    .into_iter()
                    .find(|&i| archive.by_index(i).is_ok_and(|f| f.name() == entry))
                    .context("Archive member missing")?;
                let mut member = archive.by_index(selected)?;
                let expected = member.size();
                ensure!(!output.is_symlink(), "Unsafe ZIP staging path");
                if output.exists() {
                    fs::remove_file(&output)?;
                }
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&output)?;
                let copied = std::io::copy(&mut member, &mut out)?;
                ensure!(copied == expected, "Incomplete ZIP member");
                out.sync_all()?;
                cleanup.keep();
                Ok(())
            })
            .await??;
            path
        } else {
            let bytes = location.file.size.parse::<u64>()?;
            let key = hex::encode(Sha256::digest(
                format!("{}:{}", location.file.id, content_version(&location.file)).as_bytes(),
            ));
            let partial = self.staging_dir()?.join(format!("{key}.part"));
            let received = fs::metadata(&partial)
                .map(|m| m.len())
                .unwrap_or(0)
                .min(bytes);
            self.prune(
                &self.staging_dir()?,
                STAGING_LIMIT,
                bytes - received,
                Some(STAGING_AGE),
                Some(&partial),
            )?;
            self.raw_file(s, &location.file).await?
        };
        let cleanup = Cleanup(path.clone());
        let src = path.clone();
        let extension=ext.to_owned();
        let (hash, audio, total) = tokio::task::spawn_blocking(move || -> Result<_> {
            let (clip,total)=audio::decode_preview(Box::new(fs::File::open(&src)?),&extension)?;
            Ok((hash_file(&src)?,clip,total))
        }).await??;
        self.verify_location(s, &location).await?;
        self.location(s, id)?;
        fs::rename(&path, &target)?;
        drop(cleanup);
        let duration = audio.duration();
        self.store_analysis(
            s,
            id,
            audio,
            total.or(Some(duration)),
            Some((&hash, fs::metadata(&target)?.len())),
        )
        .await?;
        sqlx::query("UPDATE source_assets SET cache_path=$1 WHERE sample_id=$2")
            .bind(target.to_string_lossy().as_ref())
            .bind(id)
            .execute(&s.db)
            .await?;
        Ok(target)
    }
    async fn store_analysis(
        &self,
        s: &AppState,
        id: &str,
        clip: audio::Audio,
        duration: Option<f64>,
        original: Option<(&str, u64)>,
    ) -> Result<audio::Audio> {
        let (clip, analysis, waveform) = tokio::task::spawn_blocking(move || {
            let analysis = audio::analyze(&clip);
            let waveform = audio::waveform(&clip, 160);
            (clip, analysis, waveform)
        })
        .await?;
        let mut sample = self.catalog.library.record(id)?.sample;
        sample.duration = duration.unwrap_or(sample.duration);
        sample.sample_rate = clip.sample_rate;
        sample.channels = clip.channels;
        let mut base = sqlx::query("SELECT payload FROM asset_metadata_base WHERE asset_id=$1")
            .bind(id)
            .fetch_optional(&s.db)
            .await?
            .and_then(|r| r.try_get::<String, _>("payload").ok())
            .and_then(|v| serde_json::from_str::<Value>(&v).ok())
            .unwrap_or(serde_json::to_value(&sample)?);
        sample.bpm = samplevault_library::library::bpm_from_name(&sample.filename).or(analysis.bpm);
        sample.key = samplevault_library::library::key_from_name(&sample.filename).or_else(|| {
            if matches!(sample.instrument.as_str(), "Drums" | "Percussion" | "FX") {
                None
            } else {
                analysis.key
            }
        });
        sample.kind = if sample.duration.max(clip.duration()) >= 1.8 && sample.bpm.is_some() {
            "Loop"
        } else {
            "One-shot"
        }
        .into();
        if let Some(coverage) = base["waveformDuration"].as_f64() {
            sample.waveform = serde_json::from_value(base["waveform"].clone()).unwrap_or(waveform);
            sample.waveform_duration = Some(coverage);
            sample.duration = base["duration"].as_f64().unwrap_or(sample.duration);
        } else {
            sample.waveform = waveform;
        }
        sample.features = analysis.features;
        sample.analysis_state = "ready".into();
        for field in [
            "bpm",
            "key",
            "kind",
            "duration",
            "sampleRate",
            "channels",
            "waveform",
            "features",
            "analysisState",
        ] {
            base[field] = serde_json::to_value(&sample)?[field].clone();
        }
        crate::metadata::record_base(s, id, &base).await?;
        self.catalog.library.connect()?.execute(
            "UPDATE samples SET payload=?1 WHERE id=?2",
            rusqlite::params![serde_json::to_string(&sample)?, id],
        )?;
        let mut tx = s.db.begin().await?;
        sqlx::query("UPDATE samples SET duration=$1,sample_rate=$2,channels=$3,bpm=CAST($4 AS DOUBLE PRECISION),audio_key=$5,waveform=$6,analysis_state='ready',kind=$8 WHERE id=$7").bind(sample.duration).bind(sample.sample_rate as i64).bind(sample.channels as i64).bind(crate::storage::optional_real(sample.bpm)).bind(&sample.key).bind(json!(sample.waveform).to_string()).bind(id).bind(&sample.kind).execute(&mut *tx).await?;
        if let Some((hash, bytes)) = original {
            sqlx::query("UPDATE samples SET sha256=$1,bytes=$2 WHERE id=$3")
                .bind(hash)
                .bind(bytes as i64)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        event_tx(&mut tx, id, "upsert").await?;
        tx.commit().await?;
        crate::metadata::sync_sample_impl(s, id, false).await?;
        Ok(clip)
    }
    pub(crate) async fn preview_on_demand(&self, s: &AppState, id: &str) -> Result<PathBuf> {
        let key = self.preview_key(id);
        let _same_sample = key.lock().await;
        let dest = self
            .catalog
            .library
            .cache_dir()
            .join(format!("preview_{id}.wav"));
        if dest.is_file()
            && !dest.is_symlink()
            && self.catalog.library.record(id)?.sample.analysis_state == "ready"
        {
            fs::File::open(&dest)?.set_modified(SystemTime::now())?;
            return Ok(dest);
        }
        if crate::media_worker::restore(s,id,&dest).await? {return Ok(dest);}
        if std::env::var("MEDIA_WORKER_MODE").as_deref()==Ok("external") && std::env::var("SAMPLEVAULT_MEDIA_WORKER").as_deref()!=Ok("1") {
            crate::catalog_audio::prioritize(s,id).await?;
            for _ in 0..80 {tokio::time::sleep(Duration::from_millis(150)).await;if dest.is_file(){return Ok(dest);}}
            return Err(PreviewPending.into());
        }
        let _slot = self.preview_slots.acquire().await?;
        let _lease = self.lease(&dest);
        let cache_guard = self.preview.lock().await;
        self.prune(
            &self.catalog.library.cache_dir(),
            PREVIEW_LIMIT,
            800_000,
            None,
            None,
        )?;
        drop(cache_guard);
        let ext = audio::validate_audio_extension(Path::new(
            &self.catalog.library.record(id)?.sample.filename,
        ))?
        .to_owned();
        let location = self.location(s, id);
        let input: Box<dyn MediaSource> = if let Ok(path) = self.catalog.library.resolve_audio(id) {
            Box::new(fs::File::open(path)?)
        } else {
            let location = location
                .as_ref()
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            self.verify_location(s, location).await?;
            let source = self.range_source(s, &location.file).await?;
            if let Some(entry) = location.entry.clone() {
                if let Some(manifest) = location.manifest.clone() {
                    let size = location.file.size.parse::<u64>()?;
                    tokio::task::spawn_blocking(move || -> Result<Box<dyn MediaSource>> {
                        let mut source = source;
                        let start =
                            samplevault_library::archive::data_start(&mut source, &manifest, size)?;
                        source.seek(SeekFrom::Start(start))?;
                        match manifest.method {
                            0 => Ok(Box::new(ReadOnlySource::new(
                                source.take(manifest.compressed),
                            ))),
                            8 => Ok(Box::new(ReadOnlySource::new(
                                flate2::read::DeflateDecoder::new(source.take(manifest.compressed)),
                            ))),
                            _ => anyhow::bail!("Unsupported ZIP compression"),
                        }
                    })
                    .await??
                } else if let Some(range) = location.range.clone() {
                    ensure!(
                        range.compressed > 0
                            && range.start.checked_add(range.compressed).is_some_and(
                                |end| end <= location.file.size.parse::<u64>().unwrap_or(0)
                            ),
                        "Invalid indexed ZIP range"
                    );
                    tokio::task::spawn_blocking(move || -> Result<Box<dyn MediaSource>> {
                        let mut source = source;
                        source.seek(SeekFrom::Start(range.start))?;
                        match range.method {
                            0 => Ok(Box::new(ReadOnlySource::new(source.take(range.compressed)))),
                            8 => Ok(Box::new(ReadOnlySource::new(
                                flate2::read::DeflateDecoder::new(source.take(range.compressed)),
                            ))),
                            _ => anyhow::bail!("Unsupported ZIP compression"),
                        }
                    })
                    .await??
                } else {
                    tokio::task::spawn_blocking(move || -> Result<Box<dyn MediaSource>> {
                        let mut archive = zip::ZipArchive::new(source)?;
                        let indices = samplevault_library::archive::safe_audio_indices(
                            &mut archive,
                            1024 * 1024 * 1024,
                        )?;
                        let index = indices
                            .into_iter()
                            .find(|&i| archive.by_index(i).is_ok_and(|f| f.name() == entry))
                            .context("Archive member missing")?;
                        let item = archive.by_index(index)?;
                        let start = item.data_start();
                        let size = item.compressed_size();
                        let method = item.compression();
                        drop(item);
                        let mut source = archive.into_inner();
                        source.seek(SeekFrom::Start(start))?;
                        match method {
                            zip::CompressionMethod::Stored => {
                                Ok(Box::new(ReadOnlySource::new(source.take(size))))
                            }
                            zip::CompressionMethod::Deflated => Ok(Box::new(ReadOnlySource::new(
                                flate2::read::DeflateDecoder::new(source.take(size)),
                            ))),
                            _ => anyhow::bail!("Unsupported ZIP compression"),
                        }
                    })
                    .await??
                }
            } else {
                Box::new(source)
            }
        };
        let decoded =
            tokio::task::spawn_blocking(move || audio::decode_preview_with_cover(input, &ext))
                .await?;
        let (clip, total, cover) = match decoded {
            Ok(v) => v,
            Err(error) => {
                let mut tx = s.db.begin().await?;
                sqlx::query("UPDATE samples SET analysis_state='failed' WHERE id=$1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                event_tx(&mut tx, id, "upsert").await?;
                tx.commit().await?;
                return Err(error);
            }
        };
        if let Ok(location) = location {
            self.verify_location(s, &location).await?;
            self.location(s, id)?;
        }
        let clip = if self.catalog.library.record(id)?.sample.analysis_state == "ready" {
            clip
        } else {
            self.store_analysis(s, id, clip, total, None).await?
        };
        if let Some(cover) = cover.filter(|_| crate::covers::configured(s)) {
            let state = s.clone();
            let asset = id.to_owned();
            tokio::spawn(async move {
                let result = async {
                    let cover_id = crate::covers::store(&state, cover).await?;
                    if let Some(row) =
                        sqlx::query("SELECT payload FROM asset_metadata_base WHERE asset_id=$1")
                            .bind(&asset)
                            .fetch_optional(&state.db)
                            .await?
                    {
                        let mut base: Value =
                            serde_json::from_str(&row.try_get::<String, _>("payload")?)?;
                        base["embeddedCoverAssetId"] = json!(cover_id);
                        crate::metadata::record_base(&state, &asset, &base).await?;
                        crate::metadata::sync_sample(&state, &asset).await?;
                    }
                    Ok::<_, anyhow::Error>(())
                }
                .await;
                if let Err(e) = result {
                    tracing::debug!(error=%e,"Embedded artwork deferred");
                }
            });
        }
        let output = dest.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mono = clip.mono();
            let frames = (clip.duration().min(12.) * 16000.) as usize;
            let samples = (0..frames)
                .map(|i| {
                    mono.get((i as f64 * clip.sample_rate as f64 / 16000.) as usize)
                        .copied()
                        .unwrap_or(0.)
                })
                .collect();
            let staging = output.with_extension(format!("{}.part", uuid::Uuid::new_v4()));
            let _cleanup = Cleanup(staging.clone());
            audio::write_wav(
                &staging,
                &audio::Audio {
                    samples,
                    sample_rate: 16000,
                    channels: 1,
                },
            )?;
            fs::rename(staging, output)?;
            Ok(())
        })
        .await??;
        Ok(dest)
    }
    pub(crate) async fn index_zip(
        &self,
        s: &AppState,
        root: &samplevault_library::cloud::WatchRoot,
        file: &DriveFile,
    ) -> Result<u64> {
        let root_id = root.id.clone();
        let file_id = file.id.clone();
        let version = content_version(file);
        let key = format!("zip-v8:{}:{}:{version}", root.id, file.id);
        if self.catalog.library.get_value(&key)?.as_deref() == Some("complete") {
            return Ok(0);
        }
        // Central-directory-only discovery also works for ZIP64 without staging the archive.
        let source = RemoteAudio::archive(s, file)?.for_index(s, file);
        let size = file.size.parse::<u64>()?;
        let entries = tokio::task::spawn_blocking(move || {
            samplevault_library::archive::directory(source, size, 200 * 1024 * 1024 * 1024)
        })
        .await??;
        crate::catalog_extras::discover_zip(s,root,file,&entries).await?;
        if crate::production::enabled(s) {
            self.catalog.library.set_value(&format!("catalog-extra-zip:{}:{}:{version}",root.id,file.id),"complete")?;
        }
        let title = Path::new(&file.name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let layout = samplevault_library::pack_layout::Layout::detect(
            &title,
            entries.iter().map(|e| e.path.as_str()),
        );
        let containing_pack = crate::pack_registry::archive_parent(&self.catalog, root, file, &layout)?;
        let logical_title = layout.pack_title(
            &title,
            entries.first().map(|e| e.path.as_str()).unwrap_or(""),
        );
        let title_series = Some(samplevault_library::pack_layout::Layout::canonical(
            &logical_title,
        ));
        let series_identity = title_series
            .as_ref()
            .map(|series| format!("pack-v4:{}", series.key));
        let archive_identity = format!(
            "drive:{}:{}",
            root.id,
            crate::drive_extract::pack_node_id(&root.id, &file.id, "")
        );
        let family_identity = series_identity
            .clone()
            .unwrap_or_else(|| archive_identity.clone());
        let multiple_groups = layout.folders.len() > 1;
        self.catalog.library.set_value(
            &format!("zip-layout-v4:{}:{}:{version}", root.id, file.id),
            &serde_json::to_string(&layout)?,
        )?;
        let lib = self.catalog.library.clone();
        let root_copy = root.clone();
        let archive = file.clone();
        let samples = tokio::task::spawn_blocking(move || -> Result<Vec<(Sample, Value, String)>> {
            let mut db = lib.connect()?;
            let tx = db.transaction()?;
            let mut samples = Vec::new();
            let series_name = if multiple_groups { None } else {title_series.as_ref().map(|series| series.name.clone())};
            for entry in entries {
                if audio::validate_audio_extension(Path::new(&entry.path)).is_err() {
                    continue;
                }
                // Discovery records metadata regardless of member size; delivery enforces its own limits.
                let path = Path::new(&entry.path);
                let id = hex::encode(Sha256::digest(
                    format!(
                        "zip:{}:{}:{}:{}",
                        root_copy.id,
                        archive.id,
                        version,
                        path.to_string_lossy()
                    )
                    .as_bytes(),
                ));
                let filename = path
                    .file_name()
                    .context("Missing archive filename")?
                    .to_string_lossy()
                    .into_owned();
                let group = layout.group(&entry.path).context("Archive layout is invalid")?;
                let normalized = layout.normalized_path(&entry.path).to_owned();
                let mut tags = layout.categories(&entry.path);
                let pack = containing_pack.as_ref().map(|parent| parent.title.as_str())
                    .or(series_name.as_deref()).unwrap_or(&group.name).to_owned();
                let pack_identity = if let Some(parent) = &containing_pack {
                    parent.identity.clone()
                } else if multiple_groups {
                    format!("{archive_identity}:{}", group.folder)
                } else {
                    series_identity
                        .clone()
                        .unwrap_or_else(|| archive_identity.clone())
                };
                let product = title_series.as_ref().map(|series| series.product.clone());
                if let Some(product) = product.as_deref().filter(|value| !value.is_empty()) {
                    if !tags.iter().any(|tag| tag.eq_ignore_ascii_case(product)) {
                        tags.push(product.to_owned());
                    }
                }
                tags.truncate(24);
                let payload = json!({
                    "archive": archive.id,
                    "archiveVersion": version,
                    "entry": entry.path,
                    "normalizedEntry": normalized,
                    "categories": layout.categories(&entry.path),
                    "product": product,
                    "manifest": entry,
                    "packFolder": group,
                    "packSeries": series_name,
                    "seriesPack": family_identity,
                });
                let mut sample = lib.record(&id).map(|record| record.sample).unwrap_or(Sample {
                    id: id.clone(),
                    name: path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .replace('_', " "),
                    filename: filename.clone(),
                    pack: pack.clone(),
                    pack_id: pack_identity.clone(),
                    pack_series_id: if containing_pack.is_some() { pack_identity.clone() } else { family_identity.clone() },
                    pack_series_name: pack.clone(),
                    pack_genre: String::new(),
                    pack_product: product.clone().unwrap_or_default(),
                    folder_path: String::new(),
                    cover_asset_id: None,
                    category_ids: vec![],
                    instrument: samplevault_library::library::infer_instrument(&normalized).into(),
                    genre: "Uncategorized".into(),
                    kind: "Loop".into(),
                    bpm: None,
                    key: None,
                    duration: 0.,
                    sample_rate: 0,
                    channels: 0,
                    bytes: entry.bytes,
                    tags: vec![],
                    waveform: vec![],
                    waveform_envelope: None,
                    waveform_v3: None,
                    waveform_duration: None,
                    features: vec![],
                    favorite: false,
                    source: "cloud".into(),
                    local_available: false,
                    ready: false,
                    color: samplevault_library::library::color_for(&id),
                    cloud_state: "online".into(),
                    analysis_state: "pending".into(),
                    created_at: chrono::Utc::now().timestamp_millis(),
                });
                sample.filename = filename;
                sample.pack = pack.clone();
                sample.pack_id = pack_identity.clone();
                sample.pack_series_id = if containing_pack.is_some() { pack_identity.clone() } else { family_identity.clone() };
                sample.pack_series_name = pack.clone();
                sample.pack_product = product.clone().unwrap_or_default();
                let folder = normalized.rsplit_once('/').map(|(p,_)|p).unwrap_or("");
                sample.folder_path = containing_pack.as_ref().map(|parent| parent.member_folder(&normalized))
                    .unwrap_or_else(|| [sample.pack_product.as_str(), folder].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/"));
                sample.tags = tags;
                tx.execute(
                    "INSERT INTO samples VALUES(?1,?2,?3,'','drive-watch',NULL,?4,0) ON CONFLICT(id) DO UPDATE SET payload=excluded.payload",
                    rusqlite::params![id, format!("remote:{id}"), serde_json::to_string(&sample)?, sample.bytes as i64],
                )?;
                tx.execute(
                    "INSERT INTO settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    rusqlite::params![format!("zip-location:{id}"), payload.to_string()],
                )?;
                samples.push((sample, payload, pack_identity));
            }
            tx.commit()?;
            Ok(samples)
        })
        .await??;
        let root = self
            .catalog
            .roots()?
            .into_iter()
            .find(|r| r.id == root_id)
            .context("Source removed while indexing")?;
        let items=samples.into_iter().map(|(sample,payload,identity)|(sample,payload,identity,file_id.clone())).collect::<Vec<_>>();
        // A ZIP next to its extracted folder must not create a second pack of the same sounds.
        let (items, _skipped) = crate::dedupe::drop_extracted_duplicates(s, &root.id, items).await?;
        let count = items.len() as u64;
        let progress_key=format!("zip-progress-v1:{}:{}:{}",root.id,file_id,content_version(file));
        self.catalog.library.set_value(&progress_key,&json!({"total":count,"completed":0}).to_string())?;
        let mut completed=0;
        for batch in items.chunks(128){
            self.publish_batch(s,&root,batch).await?;completed+=batch.len() as u64;
            self.catalog.library.set_value(&progress_key,&json!({"total":count,"completed":completed}).to_string())?;
        }
        self.catalog.library.set_value(&key, "complete")?;
        Ok(count)
    }
}
