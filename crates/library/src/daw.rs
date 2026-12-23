//! Durable, original DAW files under the selected library root.
use crate::{library::hash_file, Library, PreparedSample, RenderSpec};
use anyhow::{ensure, Context, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DawLayout {
    pub pack: String,
    pub folders: Vec<String>,
    pub filename: String,
}

#[derive(Debug)]
pub struct DawConflict(PathBuf);

impl std::fmt::Display for DawConflict {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "DAW path already exists with different content or spelling: {}", self.0.display())
    }
}

impl std::error::Error for DawConflict {}

impl DawLayout {
    pub fn from_catalog(pack: &str, folder: &str, filename: &str) -> Self {
        Self {
            pack: pack.to_owned(),
            folders: if folder.is_empty() {
                Vec::new()
            } else {
                folder.split('/').map(str::to_owned).collect()
            },
            filename: filename.to_owned(),
        }
    }

    pub fn relative_path(&self) -> Result<PathBuf> {
        ensure!(
            !self.pack.eq_ignore_ascii_case(".incoming"),
            "Reserved DAW storage folder"
        );
        ensure!(
            self.folders.len() <= 64,
            "Source folder is nested too deeply"
        );
        let mut path = PathBuf::new();
        for name in std::iter::once(&self.pack)
            .chain(&self.folders)
            .chain(std::iter::once(&self.filename))
        {
            ensure!(
                !name.is_empty()
                    && name != "."
                    && name != ".."
                    && !name.contains(['/', '\\'])
                    && !name.chars().any(char::is_control)
                    && Path::new(name)
                        .file_name()
                        .is_some_and(|value| value == name.as_str()),
                "Source name cannot be stored exactly: {name:?}"
            );
            #[cfg(windows)]
            {
                let stem = name
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .trim_end()
                    .to_ascii_uppercase();
                let device = matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                ) || ["COM", "LPT"].iter().any(|prefix| {
                    stem.strip_prefix(prefix).is_some_and(|suffix| {
                        matches!(
                            suffix,
                            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                        )
                    })
                });
                ensure!(
                    !device
                        && !name.contains([':', '*', '?', '"', '<', '>', '|'])
                        && !name.ends_with(['.', ' ']),
                    "Source name cannot be stored exactly on Windows: {name:?}"
                );
            }
            path.push(name);
        }
        crate::audio::validate_audio_extension(Path::new(&self.filename))?;
        Ok(path)
    }
}

fn ordinary_file(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(info) => {
            ensure!(
                info.is_file(),
                "DAW destination is not a regular file: {}",
                path.display()
            );
            Ok(Some(info))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn require_exact_entry(path: &Path) -> Result<()> {
    let name = path.file_name().context("Missing DAW name")?;
    for entry in fs::read_dir(path.parent().context("Missing DAW parent folder")?)? {
        if entry?.file_name() == name {
            return Ok(());
        }
    }
    Err(DawConflict(path.to_path_buf()).into())
}

fn file_stamp(meta: &Metadata) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(format!(
            "{}:{}:{}:{}:{}:{}:{}",
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec()
        ))
    }
    #[cfg(not(unix))]
    {
        // File identity/change time is needed to safely skip a digest read.
        let _ = meta;
        None
    }
}

impl Library {
    /// Resolve a previously verified original without re-reading the whole file.
    pub fn ready_daw_original(&self, id: &str) -> Result<Option<PreparedSample>> {
        let row: Option<(String, String, String, f64)> = self
            .connect()?
            .query_row(
                "SELECT path,sha256,file_stamp,duration FROM daw_originals WHERE sample_id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((path, sha256, stamp, duration)) = row else {
            return Ok(None);
        };
        let path = PathBuf::from(path);
        let Some(info) = ordinary_file(&path)? else {
            return Ok(None);
        };
        ensure!(
            self.is_vault_path(&path)?,
            "Stored DAW file escaped its library"
        );
        if file_stamp(&info).as_deref() != Some(stamp.as_str()) {
            ensure!(
                hash_file(&path)? == sha256,
                "Stored DAW file has changed: {}",
                path.display()
            );
            self.connect()?.execute(
                "UPDATE daw_originals SET file_stamp=?1 WHERE sample_id=?2 AND path=?3 AND sha256=?4",
                params![file_stamp(&info).unwrap_or_default(), id, path.to_str(), sha256],
            )?;
        }
        Ok(Some(prepared(id, &path, sha256, info.len(), duration)?))
    }

    pub fn daw_destination(&self, root: &Path, layout: &DawLayout) -> Result<PathBuf> {
        let relative = layout.relative_path()?;
        ensure!(
            !root.is_symlink() && self.is_vault_path(root)?,
            "Invalid DAW library folder"
        );
        let root = root.canonicalize()?;
        let mut folder = root.clone();
        for part in relative
            .parent()
            .context("Missing pack folder")?
            .components()
        {
            folder.push(part);
            match fs::create_dir(&folder) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    require_exact_entry(&folder)?
                }
                Err(error) => return Err(error.into()),
            }
            ensure!(
                fs::symlink_metadata(&folder)?.is_dir()
                    && folder.canonicalize()?.starts_with(&root),
                "DAW folder is unsafe: {}",
                folder.display()
            );
        }
        Ok(root.join(relative))
    }

    /// Adopt an identical existing original without overwriting user or project files.
    pub fn reuse_daw_destination(
        &self,
        id: &str,
        root: &Path,
        layout: &DawLayout,
        hash: &str,
        bytes: u64,
    ) -> Result<Option<PreparedSample>> {
        let target = self.daw_destination(root, layout)?;
        let Some(info) = ordinary_file(&target)? else {
            return Ok(None);
        };
        require_exact_entry(&target)?;
        if info.len() != bytes || hash_file(&target)? != hash {
            return Err(DawConflict(target).into());
        }
        Ok(Some(self.record_daw_original(id, &target, hash, &info)?))
    }

    /// Publish a same-volume transfer which already passed the source SHA-256 check.
    pub fn finish_daw_original(
        &self,
        id: &str,
        root: &Path,
        layout: &DawLayout,
        partial: &Path,
        hash: &str,
        bytes: u64,
    ) -> Result<PreparedSample> {
        ensure!(
            crate::cloud::valid_sha(hash),
            "Original checksum is invalid"
        );
        let target = self.daw_destination(root, layout)?;
        let expected_stage = root.join(".incoming");
        ensure!(
            partial.parent() == Some(expected_stage.as_path())
                && !expected_stage.is_symlink()
                && ordinary_file(partial)?.is_some_and(|file| file.len() == bytes),
            "DAW transfer file is invalid"
        );
        match tempfile::TempPath::try_from_path(partial)?.persist_noclobber(&target) {
            Ok(()) => {
                #[cfg(unix)]
                File::open(target.parent().context("Missing DAW folder")?)?.sync_all()?;
                let info = ordinary_file(&target)?.context("Published DAW file is missing")?;
                self.record_daw_original(id, &target, hash, &info)
            }
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => self
                .reuse_daw_destination(id, root, layout, hash, bytes)?
                .context("DAW destination changed during transfer"),
            Err(error) => Err(error.error.into()),
        }
    }

    /// Reorganize a previously downloaded file lazily, keeping its old path on disk.
    pub fn copy_legacy_daw_original(
        &self,
        id: &str,
        root: &Path,
        layout: &DawLayout,
        source: &Path,
        expected: &str,
    ) -> Result<PreparedSample> {
        ensure!(
            crate::cloud::valid_sha(expected) && self.is_vault_path(source)?,
            "Legacy DAW file has no verified source"
        );
        let bytes = ordinary_file(source)?
            .context("Legacy DAW file is missing")?
            .len();
        if let Some(prepared) = self.reuse_daw_destination(id, root, layout, expected, bytes)? {
            return Ok(prepared);
        }
        let staging = crate::cloud::incoming_at(self, root)?;
        self.ensure_space(&staging, bytes)?;
        let mut temporary = tempfile::NamedTempFile::new_in(staging)?;
        let mut input = File::open(source)?;
        let mut hash = Sha256::new();
        let mut written = 0;
        let mut buffer = [0; 64 * 1024];
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            written += count as u64;
            ensure!(written <= bytes, "Legacy DAW file changed while copying");
            hash.update(&buffer[..count]);
            temporary.write_all(&buffer[..count])?;
        }
        ensure!(
            written == bytes && hex::encode(hash.finalize()) == expected,
            "Legacy DAW file changed while copying"
        );
        temporary.as_file().sync_all()?;
        let path = temporary.into_temp_path();
        self.finish_daw_original(id, root, layout, &path, expected, bytes)
    }

    fn record_daw_original(
        &self,
        id: &str,
        path: &Path,
        hash: &str,
        info: &Metadata,
    ) -> Result<PreparedSample> {
        let path_text = path.to_str().context("DAW storage path is not UTF-8")?;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let duration: f64 = tx.query_row(
            "SELECT COALESCE(json_extract(payload,'$.duration'),0) FROM samples WHERE id=?1",
            [id],
            |r| r.get(0),
        )?;
        tx.execute("INSERT INTO daw_originals(sample_id,path,sha256,bytes,duration,file_stamp)
            VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(sample_id) DO UPDATE SET
            path=excluded.path,sha256=excluded.sha256,bytes=excluded.bytes,duration=excluded.duration,file_stamp=excluded.file_stamp",
            params![id, path_text, hash, info.len(), duration, file_stamp(info).unwrap_or_default()])?;
        tx.execute(
            "UPDATE samples SET vault_path=?1 WHERE id=?2",
            params![path_text, id],
        )?;
        tx.commit()?;
        prepared(id, path, hash.to_owned(), info.len(), duration)
    }
}

fn prepared(
    id: &str,
    path: &Path,
    sha256: String,
    bytes: u64,
    duration: f64,
) -> Result<PreparedSample> {
    Ok(PreparedSample {
        sample_id: id.to_owned(),
        path: path
            .to_str()
            .context("DAW storage path is not UTF-8")?
            .to_owned(),
        sha256,
        bytes,
        duration,
        spec: RenderSpec::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cloud::{Catalog, DriveFile},
        LibraryConfig,
    };

    #[test]
    fn originals_share_the_configured_pack_tree_and_preserve_existing_paths() {
        let scratch = tempfile::tempdir().unwrap();
        let library = Library::open(LibraryConfig {
            data_dir: scratch.path().join("data"),
            music_dir: scratch.path().join("music"),
            min_free_bytes: 0,
        })
        .unwrap();
        let selected = scratch.path().join("selected");
        fs::create_dir(&selected).unwrap();
        let root = PathBuf::from(library.choose_vault(&selected).unwrap());
        let catalog = Catalog::new(library.clone()).unwrap();
        catalog.add_root("source", "ต้นทาง", true, false).unwrap();
        let watch = catalog.roots().unwrap().remove(0);
        let mut ids = Vec::new();
        for source in ["fileA", "fileB", "fileC"] {
            catalog
                .upsert(
                    &watch,
                    &DriveFile {
                        id: source.into(),
                        name: "เบส A#.WAV".into(),
                        parents: vec![watch.id.clone()],
                        version: "1".into(),
                        size: "4".into(),
                        ..Default::default()
                    },
                    "fixture",
                )
                .unwrap();
            ids.push(catalog.sample_source_id(&watch, source).unwrap().unwrap());
        }
        let drum = DawLayout::from_catalog("Bright Day", "Drums/Kicks", "เบส A#.WAV");
        let loop_layout = DawLayout::from_catalog("Bright Day", "Loops", "เบส A#.WAV");
        let expected = hex::encode(Sha256::digest(b"wave"));
        let legacy = root.join("old-object");
        fs::create_dir(&legacy).unwrap();
        let old_path = legacy.join("เบส A#.WAV");
        fs::write(&old_path, b"wave").unwrap();

        let first = library
            .copy_legacy_daw_original(&ids[0], &root, &drum, &old_path, &expected)
            .unwrap();
        assert_eq!(
            Path::new(&first.path),
            root.join("Bright Day/Drums/Kicks/เบส A#.WAV")
        );
        assert_eq!(fs::read(&old_path).unwrap(), b"wave");
        assert_eq!(
            library.ready_daw_original(&ids[0]).unwrap().unwrap().path,
            first.path
        );
        assert_eq!(
            library.resolve_audio(&ids[0]).unwrap(),
            Path::new(&first.path)
        );

        let stage = crate::cloud::incoming_at(&library, &root).unwrap();
        let part = stage.join("member.part");
        fs::write(&part, b"wave").unwrap();
        let second = library
            .finish_daw_original(&ids[1], &root, &loop_layout, &part, &expected, 4)
            .unwrap();
        assert_eq!(
            Path::new(&second.path),
            root.join("Bright Day/Loops/เบส A#.WAV")
        );
        assert!(!part.exists());
        let reused = library
            .reuse_daw_destination(&ids[2], &root, &loop_layout, &expected, 4)
            .unwrap()
            .unwrap();
        assert_eq!(second.path, reused.path);
        assert_eq!(library.stats().unwrap().vault_bytes, 8);

        fs::write(&part, b"else").unwrap();
        let other = hex::encode(Sha256::digest(b"else"));
        assert!(library
            .finish_daw_original(&ids[2], &root, &drum, &part, &other, 4)
            .is_err());
        assert_eq!(fs::read(&first.path).unwrap(), b"wave");
        assert_eq!(fs::read(&second.path).unwrap(), b"wave");
        assert!(
            DawLayout::from_catalog("Pack", "Loops/../Drums", "Kick.wav")
                .relative_path()
                .is_err()
        );
        assert!(DawLayout::from_catalog("Pack", "", "Kicks/Kick.wav")
            .relative_path()
            .is_err());

        fs::write(&first.path, b"else").unwrap();
        assert!(library.ready_daw_original(&ids[0]).is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(scratch.path(), root.join("Link")).unwrap();
            let unsafe_path = DawLayout::from_catalog("Link", "", "Kick.wav");
            assert!(library.daw_destination(&root, &unsafe_path).is_err());
        }
    }
}
