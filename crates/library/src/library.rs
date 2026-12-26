use crate::{audio, *};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::{params, params_from_iter, types::Value, Connection};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    collections::HashMap,
    sync::Mutex,
    time::UNIX_EPOCH,
};
use walkdir::WalkDir;

/// Which filter dimension a facet query leaves out.
#[derive(Clone, Copy, Default)]
struct Skip {
    instrument: bool,
    types: bool,
    genre: bool,
}

/// Classification of every sample, held in memory for instant facet counts.
struct FacetIndex {
    ids: Vec<String>,
    visible: Vec<bool>,
    /// Pack key (packId, else pack title) per sample.
    pack: Vec<String>,
    instrument: Vec<Option<u16>>,
    genres: Vec<Vec<u16>>,
    types: Vec<Vec<u16>>,
    /// Interned values; lookups are case-insensitive.
    values: Vec<String>,
    lookup: HashMap<String, u16>,
}

impl FacetIndex {
    fn load(db: &Connection) -> Result<Self> {
        let mut index = FacetIndex { ids: vec![], visible: vec![], pack: vec![], instrument: vec![], genres: vec![], types: vec![], values: vec![], lookup: HashMap::new() };
        let mut position: HashMap<String, usize> = HashMap::new();
        let mut done = db.prepare("SELECT sample_id, visible, pack FROM sample_facets_done")?;
        let mut rows = done.query([])?;
        while let Some(r) = rows.next()? {
            position.insert(r.get(0)?, index.ids.len());
            index.ids.push(r.get(0)?);
            index.visible.push(r.get(1)?);
            index.pack.push(r.get(2)?);
            index.instrument.push(None);
            index.genres.push(vec![]);
            index.types.push(vec![]);
        }
        let mut facets = db.prepare("SELECT sample_id, facet, value FROM sample_facets")?;
        let mut rows = facets.query([])?;
        while let Some(r) = rows.next()? {
            let Some(&i) = position.get(&r.get::<_, String>(0)?) else { continue };
            let facet: String = r.get(1)?;
            let value = index.intern(&facet, &r.get::<_, String>(2)?);
            match facet.as_str() {
                "instrument" => index.instrument[i] = Some(value),
                "genre" => index.genres[i].push(value),
                "type" => index.types[i].push(value),
                _ => {}
            }
        }
        Ok(index)
    }

    /// Values are interned per facet: the instrument "Guitar" and the sound type
    /// "guitar" stay separate (and keep their own spelling).
    fn intern(&mut self, facet: &str, value: &str) -> u16 {
        let key = format!("{facet}:{}", value.to_lowercase());
        if let Some(&id) = self.lookup.get(&key) {
            return id;
        }
        let id = self.values.len() as u16;
        self.values.push(value.to_owned());
        self.lookup.insert(key, id);
        id
    }

    fn value_id(&self, facet: &str, value: &str) -> Option<u16> {
        self.lookup.get(&format!("{facet}:{}", value.to_lowercase())).copied()
    }
}

/// What a pack is, from its sounds (see [`Library::pack_profiles`]).
#[derive(Debug, Clone, Default)]
pub struct PackProfile {
    pub genres: Vec<String>,
    /// Dominant instrument and its share of the pack (0..1).
    pub instrument: Option<(String, f64)>,
}

/// A pack's label for the library: its genres; else the genres of a pack from
/// the same series (same leading brand word, e.g. "DVRKCLOUD"); else an
/// instrument named in its title; else its main instrument when it makes up at
/// least 40% of the pack; else "Various".
pub fn pack_label(id: &str, name: &str, profiles: &HashMap<String, PackProfile>, names: &HashMap<String, String>) -> String {
    let profile = profiles.get(id).cloned().unwrap_or_default();
    if !profile.genres.is_empty() {
        return profile.genres.join(" · ");
    }
    const GENERIC: &[&str] = &["splice", "sounds", "sound", "samples", "sample", "the", "sonic", "music", "studio", "studios", "pack", "vol", "dharma"];
    let brand = |n: &str| crate::sound_types::tokens(n).into_iter().find(|w| w.len() >= 4 && !GENERIC.contains(&w.as_str()));
    if let Some(b) = brand(name) {
        let mut sibling: Vec<&String> = names
            .iter()
            .filter(|(other, other_name)| other.as_str() != id && brand(other_name).as_deref() == Some(b.as_str()))
            .filter_map(|(other, _)| profiles.get(other).filter(|p| !p.genres.is_empty()).map(|p| &p.genres[0]))
            .collect();
        sibling.sort();
        if let Some(g) = sibling.first() {
            return (*g).clone();
        }
    }
    // An instrument named in the pack title ("Guitar Essentials", "Mad Zoo Drums",
    // "Atmos") beats the catalog's per-sound instrument, which can be wrong.
    let titled = crate::sound_types::classify(&crate::sound_types::SoundInfo { name, instrument: "Other", ..Default::default() }).instrument;
    if let Some(instrument) = titled {
        return instrument;
    }
    match profile.instrument {
        Some((instrument, share)) if share >= 0.4 => instrument,
        _ => "Various".into(),
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FacetValue {
    pub value: String,
    pub count: u64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct InstrumentFacet {
    pub value: String,
    pub count: u64,
    pub types: Vec<FacetValue>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Chip {
    pub value: String,
    pub count: u64,
    /// "", "include" or "exclude".
    pub state: &'static str,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SmartFacets {
    pub total: u64,
    pub instruments: Vec<InstrumentFacet>,
    pub genres: Vec<FacetValue>,
    pub chips: Vec<Chip>,
}

#[derive(Clone)]
pub struct LibraryConfig {
    pub data_dir: PathBuf,
    pub music_dir: PathBuf,
    pub min_free_bytes: u64,
}
#[derive(Clone)]
pub struct Library {
    pub config: LibraryConfig,
    pub db_path: PathBuf,
    background_facets: bool,
}
#[derive(Clone)]
pub struct SampleRecord {
    pub sample: Sample,
    pub hash: String,
    pub source_path: PathBuf,
    pub root_id: String,
    pub vault_path: Option<PathBuf>,
}

impl Library {
    pub fn open(mut config: LibraryConfig) -> Result<Self> {
        fs::create_dir_all(&config.data_dir)?;
        fs::create_dir_all(&config.music_dir)?;
        config.data_dir = config.data_dir.canonicalize()?;
        config.music_dir = config.music_dir.canonicalize()?;
        fs::create_dir_all(config.data_dir.join("preview-cache"))?;
        let this = Self {
            db_path: config.data_dir.join("library.sqlite"),
            config,
            background_facets: false,
        };
        let db = this.connect()?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS samples (
            id TEXT PRIMARY KEY, content_hash TEXT NOT NULL UNIQUE, payload TEXT NOT NULL,
            source_path TEXT NOT NULL, root_id TEXT NOT NULL, vault_path TEXT,
            source_size INTEGER NOT NULL, source_mtime INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS sample_source ON samples(source_path);
        CREATE VIRTUAL TABLE IF NOT EXISTS sample_search USING fts5(sample_id UNINDEXED,name,pack,tags,instrument,genre, tokenize='unicode61 remove_diacritics 2');
        CREATE TRIGGER IF NOT EXISTS sample_insert AFTER INSERT ON samples BEGIN
            INSERT INTO sample_search VALUES(new.id,json_extract(new.payload,'$.name'),json_extract(new.payload,'$.pack'),json_extract(new.payload,'$.tags'),json_extract(new.payload,'$.instrument'),json_extract(new.payload,'$.genre'));
        END;
        CREATE TRIGGER IF NOT EXISTS sample_update AFTER UPDATE OF payload ON samples BEGIN
            DELETE FROM sample_search WHERE sample_id=old.id;
            INSERT INTO sample_search VALUES(new.id,json_extract(new.payload,'$.name'),json_extract(new.payload,'$.pack'),json_extract(new.payload,'$.tags'),json_extract(new.payload,'$.instrument'),json_extract(new.payload,'$.genre'));
        END;
        CREATE TRIGGER IF NOT EXISTS sample_delete AFTER DELETE ON samples BEGIN DELETE FROM sample_search WHERE sample_id=old.id; END;
        CREATE TABLE IF NOT EXISTS roots(id TEXT PRIMARY KEY,path TEXT NOT NULL UNIQUE,name TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS storage_roots(path TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS sample_aliases(alias_id TEXT PRIMARY KEY REFERENCES samples(id) ON DELETE CASCADE,canonical_id TEXT NOT NULL REFERENCES samples(id));
        CREATE TABLE IF NOT EXISTS prepared(sample_id TEXT NOT NULL,spec_key TEXT NOT NULL,path TEXT NOT NULL UNIQUE,sha256 TEXT NOT NULL,bytes INTEGER NOT NULL,duration REAL NOT NULL,PRIMARY KEY(sample_id,spec_key));
        CREATE TABLE IF NOT EXISTS daw_originals(sample_id TEXT PRIMARY KEY REFERENCES samples(id) ON DELETE CASCADE,
            path TEXT NOT NULL,sha256 TEXT NOT NULL,bytes INTEGER NOT NULL,duration REAL NOT NULL,file_stamp TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS collections(id TEXT PRIMARY KEY,name TEXT NOT NULL,color TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS collection_samples(collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,sample_id TEXT NOT NULL REFERENCES samples(id) ON DELETE CASCADE,PRIMARY KEY(collection_id,sample_id));
        CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,kind TEXT NOT NULL,sample_id TEXT,payload TEXT NOT NULL,state TEXT NOT NULL DEFAULT 'queued',attempts INTEGER NOT NULL DEFAULT 0,progress INTEGER NOT NULL DEFAULT 0,error TEXT,next_retry INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE IF NOT EXISTS cloud_files(sample_id TEXT PRIMARY KEY,drive_id TEXT NOT NULL);")?;
        if db.prepare("SELECT visible, input, pack FROM sample_facets_done LIMIT 0").is_err() {
            // Dropping the table must also force a full rebuild: the stored version
            // would otherwise say "classified" and almost every sound would vanish.
            db.execute_batch("DROP TABLE IF EXISTS sample_facets_done; DROP TRIGGER IF EXISTS sample_facets_update; DROP TRIGGER IF EXISTS sample_facets_update2;
                DELETE FROM settings WHERE key='sample_facets_version';")?;
        }
        // Smart categories (sound_types): classified incrementally. Any change to a
        // sample marks it dirty; the next query reclassifies it only if the inputs
        // that matter (name, folder, tags, pack, instrument, genre, visibility)
        // actually changed, so favourites, waveforms or cover updates cost nothing.
        db.execute_batch("CREATE TABLE IF NOT EXISTS sample_facets(sample_id TEXT NOT NULL, facet TEXT NOT NULL, value TEXT NOT NULL COLLATE NOCASE, PRIMARY KEY(facet,value,sample_id)) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS sample_facets_sample ON sample_facets(sample_id);
        CREATE TABLE IF NOT EXISTS sample_facets_done(sample_id TEXT PRIMARY KEY, visible INTEGER NOT NULL DEFAULT 1, input TEXT NOT NULL DEFAULT '', pack TEXT NOT NULL DEFAULT '') WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sample_facets_dirty(sample_id TEXT PRIMARY KEY) WITHOUT ROWID;
        CREATE TRIGGER IF NOT EXISTS sample_facets_insert4 AFTER INSERT ON samples BEGIN
            DELETE FROM sample_facets_dirty WHERE sample_id=new.id; INSERT INTO sample_facets_dirty VALUES(new.id); END;
        CREATE TRIGGER IF NOT EXISTS sample_facets_update4 AFTER UPDATE OF payload, vault_path ON samples BEGIN
            DELETE FROM sample_facets_dirty WHERE sample_id=new.id; INSERT INTO sample_facets_dirty VALUES(new.id); END;
        CREATE TRIGGER IF NOT EXISTS sample_facets_delete4 AFTER DELETE ON samples BEGIN
            DELETE FROM sample_facets_done WHERE sample_id=old.id; DELETE FROM sample_facets WHERE sample_id=old.id;
            DELETE FROM sample_facets_dirty WHERE sample_id=old.id; END;
        DROP TRIGGER IF EXISTS sample_facets_insert3; DROP TRIGGER IF EXISTS sample_facets_update3; DROP TRIGGER IF EXISTS sample_facets_delete3;
        DROP TRIGGER IF EXISTS sample_facets_insert; DROP TRIGGER IF EXISTS sample_facets_update; DROP TRIGGER IF EXISTS sample_facets_delete; DROP TRIGGER IF EXISTS sample_facets_insert2; DROP TRIGGER IF EXISTS sample_facets_update2; DROP TRIGGER IF EXISTS sample_facets_delete2;")?;
        if this.get_value("search_schema")?.as_deref() != Some("2") {
            db.execute_batch("DROP TRIGGER IF EXISTS sample_insert; DROP TRIGGER IF EXISTS sample_update; DROP TRIGGER IF EXISTS sample_delete;
            DELETE FROM sample_search;
            INSERT INTO sample_search(rowid,sample_id,name,pack,tags,instrument,genre) SELECT rowid,id,json_extract(payload,'$.name'),json_extract(payload,'$.pack'),json_extract(payload,'$.tags'),json_extract(payload,'$.instrument'),json_extract(payload,'$.genre') FROM samples;
            CREATE TRIGGER sample_insert AFTER INSERT ON samples BEGIN INSERT INTO sample_search(rowid,sample_id,name,pack,tags,instrument,genre) VALUES(new.rowid,new.id,json_extract(new.payload,'$.name'),json_extract(new.payload,'$.pack'),json_extract(new.payload,'$.tags'),json_extract(new.payload,'$.instrument'),json_extract(new.payload,'$.genre')); END;
            CREATE TRIGGER sample_update AFTER UPDATE OF payload ON samples BEGIN DELETE FROM sample_search WHERE rowid=old.rowid; INSERT INTO sample_search(rowid,sample_id,name,pack,tags,instrument,genre) VALUES(new.rowid,new.id,json_extract(new.payload,'$.name'),json_extract(new.payload,'$.pack'),json_extract(new.payload,'$.tags'),json_extract(new.payload,'$.instrument'),json_extract(new.payload,'$.genre')); END;
            CREATE TRIGGER sample_delete AFTER DELETE ON samples BEGIN DELETE FROM sample_search WHERE rowid=old.rowid; END;
            CREATE INDEX IF NOT EXISTS sample_recent_idx ON samples(json_extract(payload,'$.createdAt') DESC,id);
            CREATE INDEX IF NOT EXISTS sample_name_idx ON samples(json_extract(payload,'$.name') COLLATE NOCASE,id);
            CREATE INDEX IF NOT EXISTS sample_bpm_idx ON samples(json_extract(payload,'$.bpm'),id);
            CREATE INDEX IF NOT EXISTS sample_duration_idx ON samples(json_extract(payload,'$.duration'),id);
            CREATE INDEX IF NOT EXISTS sample_instrument_idx ON samples(json_extract(payload,'$.instrument'));
            CREATE INDEX IF NOT EXISTS sample_genre_idx ON samples(json_extract(payload,'$.genre'));")?;
            this.set_value("search_schema", "2")?;
        }
        // Covers every value PACK_LIST_SQL reads, so the pack list never parses
        // the JSON of each sound (about 100 ms -> 6 ms for 20 000 sounds).
        db.execute_batch("DROP INDEX IF EXISTS sample_pack_catalog_idx; CREATE INDEX IF NOT EXISTS sample_pack_list_idx ON samples(COALESCE(NULLIF(json_extract(payload,'$.packId'),''),json_extract(payload,'$.pack')),COALESCE(json_extract(payload,'$.ownerHidden'),0),json_extract(payload,'$.cloudState'),vault_path,json_extract(payload,'$.source'),COALESCE(NULLIF(json_extract(payload,'$.packSeriesName'),''),json_extract(payload,'$.pack')),json_extract(payload,'$.color'),json_extract(payload,'$.genre'),json_extract(payload,'$.coverAssetId'),json_extract(payload,'$.createdAt'));")?;
        let root = this.config.music_dir.join("Library");
        fs::create_dir_all(&root)?;
        db.execute(
            "INSERT OR IGNORE INTO storage_roots(path) VALUES(?1)",
            [root.to_string_lossy().as_ref()],
        )?;
        if this.get_value("vault_root")?.is_none() {
            this.set_value("vault_root", &root.to_string_lossy())?;
        }
        Ok(this)
    }

    pub fn connect(&self) -> Result<Connection> {
        let db = Connection::open(&self.db_path)?;
        db.busy_timeout(std::time::Duration::from_secs(20))?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;",
        )?;
        Ok(db)
    }
    pub fn cache_dir(&self) -> PathBuf {
        self.config.data_dir.join("preview-cache")
    }
    /// Pictures kept on this computer (pack covers, artist photos). Kept
    /// apart from the preview cache, which the user can clear.
    pub fn artwork_dir(&self) -> PathBuf {
        self.config.data_dir.join("artwork")
    }
    /// Detailed waveforms fetched from the server, kept for good.
    pub fn waveform_dir(&self) -> PathBuf {
        self.config.data_dir.join("waveforms")
    }
    pub fn vault_root(&self) -> Result<PathBuf> {
        Ok(PathBuf::from(
            self.get_value("vault_root")?
                .context("Vault root is missing")?,
        ))
    }
    pub fn get_value(&self, key: &str) -> Result<Option<String>> {
        use rusqlite::OptionalExtension;
        Ok(self
            .connect()?
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }
    pub fn set_value(&self, key: &str, value: &str) -> Result<()> {
        self.connect()?.execute("INSERT INTO settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key,value])?;
        Ok(())
    }
    /// Several key/value writes in one transaction (one connection, one fsync).
    pub fn set_values(&self, pairs: &[(String, String)]) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for (key, value) in pairs {
            tx.execute("INSERT INTO settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, value])?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Values for many keys in one query (missing keys are absent).
    pub fn get_values(&self, keys: &[String]) -> Result<std::collections::HashMap<String, String>> {
        let mut out = std::collections::HashMap::new();
        if keys.is_empty() {
            return Ok(out);
        }
        let db = self.connect()?;
        for chunk in keys.chunks(500) {
            let sql = format!("SELECT key,value FROM settings WHERE key IN ({})", vec!["?"; chunk.len()].join(","));
            let mut statement = db.prepare(&sql)?;
            let rows = statement.query_map(rusqlite::params_from_iter(chunk), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (k, v) = row?;
                out.insert(k, v);
            }
        }
        Ok(out)
    }
    pub fn delete_value(&self, key: &str) -> Result<()> {
        self.connect()?.execute("DELETE FROM settings WHERE key=?1", [key])?;
        Ok(())
    }
    pub fn settings(&self) -> Result<Settings> {
        let mut settings: Settings = self
            .get_value("app_settings")?
            .map(|v| serde_json::from_str(&v))
            .transpose()?
            .unwrap_or_default();
        // 10 GB was the old default and stopped downloads on computers with a
        // few GB free. Until the user saves a reserve of their own, read the
        // old default as the new one.
        if settings.min_free_gb == 10 && self.get_value(RESERVE_CHOSEN)?.is_none() {
            settings.min_free_gb = Settings::default().min_free_gb;
        }
        Ok(settings)
    }
    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        ensure!(
            ["th", "en"].contains(&settings.language.as_str()),
            "Choose Thai or English"
        );
        ensure!(
            ["dark", "light", "system"].contains(&settings.theme.as_str()),
            "Invalid appearance setting"
        );
        ensure!(
            ["comfortable", "compact"].contains(&settings.density.as_str()),
            "Invalid list density"
        );
        ensure!(
            ["list", "compact", "gallery", "folder"].contains(&settings.sample_view.as_str()),
            "Invalid library view"
        );
        ensure!(
            [90, 100, 110, 120].contains(&settings.text_scale),
            "Choose a supported text size"
        );
        ensure!(
            (1..=256).contains(&settings.cache_limit_gb),
            "Cache limit must be 1–256 GB"
        );
        ensure!(
            (1..=100).contains(&settings.min_free_gb),
            "Keep 1–100 GB of free space"
        );
        self.set_value("app_settings", &serde_json::to_string(settings)?)?;
        self.set_value(RESERVE_CHOSEN, "1")
    }
    pub fn choose_vault(&self, path: &Path) -> Result<String> {
        let path = path.canonicalize()?;
        ensure!(path.is_dir(), "Choose an existing local folder");
        ensure!(
            !looks_cloud_managed(&path),
            "DAW files need a local folder outside Google Drive, Dropbox, OneDrive or iCloud"
        );
        let root = path.join(crate::relocate::VAULT_FOLDER);
        fs::create_dir_all(&root)?;
        let canonical = root.canonicalize()?;
        self.connect()?.execute(
            "INSERT OR IGNORE INTO storage_roots VALUES(?1)",
            [canonical.to_string_lossy().as_ref()],
        )?;
        self.set_value("vault_root", &canonical.to_string_lossy())?;
        Ok(canonical.to_string_lossy().into_owned())
    }
    pub fn register_root(&self, path: &Path) -> Result<ImportRoot> {
        use rusqlite::OptionalExtension;
        let path = path.canonicalize()?;
        ensure!(path.is_dir(), "Choose a folder containing samples");
        let db = self.connect()?;
        let existing: Option<String> = db
            .query_row(
                "SELECT id FROM roots WHERE path=?1",
                [path.to_string_lossy().as_ref()],
                |r| r.get(0),
            )
            .optional()?;
        let id = existing.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        db.execute(
            "INSERT OR IGNORE INTO roots VALUES(?1,?2,?3)",
            params![id, path.to_string_lossy(), name],
        )?;
        Ok(ImportRoot { id, name })
    }
    pub fn root_path(&self, id: &str) -> Result<PathBuf> {
        let path: String = self
            .connect()?
            .query_row("SELECT path FROM roots WHERE id=?1", [id], |r| r.get(0))
            .context("This import folder has not been authorized")?;
        Ok(PathBuf::from(path)
            .canonicalize()
            .context("Import drive is unavailable")?)
    }

    pub fn import_folder(
        &self,
        root_id: &str,
        mut report: impl FnMut(ImportProgress),
        cancelled: impl Fn() -> bool,
    ) -> Result<ImportProgress> {
        let root = self.root_path(root_id)?;
        let mut status = ImportProgress {
            running: true,
            ..Default::default()
        };
        for entry in WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !e.file_name().to_string_lossy().starts_with('.') || e.depth() == 0)
        {
            if cancelled() {
                status.current = "Import paused. Import this folder again to resume.".into();
                break;
            }
            let entry = match entry {
                Ok(v) => v,
                Err(e) => {
                    status.failed += 1;
                    status.error = Some(e.to_string());
                    continue;
                }
            };
            if !entry.file_type().is_file()
                || audio::validate_audio_extension(entry.path()).is_err()
            {
                continue;
            }
            status.scanned += 1;
            status.current = entry.file_name().to_string_lossy().into_owned();
            match self.import_file(root_id, entry.path(), "local", None) {
                Ok(Some(_)) => status.imported += 1,
                Ok(None) => status.skipped += 1,
                Err(e) => {
                    status.failed += 1;
                    status.error = Some(format!("{}: {e:#}", status.current));
                }
            }
            report(status.clone());
        }
        status.running = false;
        report(status.clone());
        Ok(status)
    }

    pub fn import_file(
        &self,
        root_id: &str,
        path: &Path,
        source: &str,
        overrides: Option<SamplePatch>,
    ) -> Result<Option<Sample>> {
        let path = path.canonicalize()?;
        if source == "demo" {
            ensure!(
                path.starts_with(self.config.data_dir.canonicalize()?),
                "Demo file is outside application storage"
            );
        } else {
            ensure!(
                path.starts_with(self.root_path(root_id)?),
                "File is outside the selected import folder"
            );
        }
        audio::validate_audio_extension(&path)?;
        let meta = fs::metadata(&path)?;
        ensure!(
            meta.len() <= 512 * 1024 * 1024,
            "A sample file may be at most 512 MB"
        );
        let mtime = meta.modified()?.duration_since(UNIX_EPOCH)?.as_millis() as i64;
        let db = self.connect()?;
        let already: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM samples WHERE source_path=?1 AND source_size=?2 AND source_mtime=?3)", params![path.to_string_lossy(),meta.len() as i64,mtime], |r|r.get(0))?;
        if already {
            return Ok(None);
        }
        let hash = hash_file(&path)?;
        let duplicate: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM samples WHERE content_hash=?1)",
            [&hash],
            |r| r.get(0),
        )?;
        if duplicate {
            return Ok(None);
        }
        let audio = audio::decode(&path)?;
        let analysis = audio::analyze(&audio);
        let filename = path
            .file_name()
            .context("Invalid filename")?
            .to_string_lossy()
            .into_owned();
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let lower = stem.to_lowercase();
        let instrument = infer_instrument(&lower);
        let bpm = bpm_from_name(&stem).or(analysis.bpm);
        let key = key_from_name(&stem).or(analysis.key);
        let kind = if audio.duration() >= 1.8 && bpm.is_some() {
            "Loop"
        } else {
            "One-shot"
        };
        let pack = path
            .parent()
            .and_then(|v| v.file_name())
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut sample = Sample {
            id: hash.clone(),
            pack_product: String::new(),
            folder_path: String::new(),
            name: stem.replace('_', " "),
            filename,
            pack,
            pack_id: String::new(),
            pack_series_id: String::new(),
            pack_series_name: String::new(),
            pack_genre: String::new(),
            cover_asset_id: None,
            category_ids: vec![],
            instrument: instrument.into(),
            genre: "Uncategorized".into(),
            kind: kind.into(),
            bpm,
            key,
            duration: audio.duration(),
            sample_rate: audio.sample_rate,
            channels: audio.channels,
            bytes: meta.len(),
            tags: lower
                .split(['_', '-', ' '])
                .filter(|s| s.len() > 2)
                .take(8)
                .map(str::to_string)
                .collect(),
            waveform: audio::waveform(&audio, 160),
            waveform_envelope: None,
            waveform_v3: None,
            waveform_duration: Some(audio.duration()),
            features: analysis.features,
            favorite: false,
            source: source.into(),
            local_available: true,
            ready: false,
            color: color_for(&hash),
            cloud_state: "local".into(),
            analysis_state: "ready".into(),
            created_at: chrono::Utc::now().timestamp_millis(),
        };
        if let Some(patch) = overrides {
            apply_patch(&mut sample, patch)?;
        }
        db.execute(
            "INSERT OR IGNORE INTO samples VALUES(?1,?2,?3,?4,?5,NULL,?6,?7)",
            params![
                sample.id,
                hash,
                serde_json::to_string(&sample)?,
                path.to_string_lossy(),
                root_id,
                meta.len() as i64,
                mtime
            ],
        )?;
        Ok(Some(sample))
    }

    /// Sounds of a pack (by name) the library has, not counting removed ones.
    pub fn pack_sample_count(&self, pack: &str) -> Result<usize> {
        let n: i64 = self.connect()?.query_row(
            "SELECT count(*) FROM samples WHERE json_extract(payload,'$.pack')=?1 AND COALESCE(json_extract(payload,'$.cloudState'),'')!='removed'",
            [pack],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// Cloud sounds in this library that are still published.
    pub fn cloud_sample_count(&self) -> Result<u64> {
        let n: i64 = self.connect()?.query_row(
            "SELECT count(*) FROM samples WHERE json_extract(payload,'$.source')='cloud' AND COALESCE(json_extract(payload,'$.cloudState'),'')!='removed'",
            [],
            |r| r.get(0),
        )?;
        Ok(n as u64)
    }

    /// The pictures of every pack here, each once.
    pub fn cover_ids(&self) -> Result<Vec<String>> {
        let db = self.connect()?;
        let mut query = db.prepare("SELECT DISTINCT json_extract(payload,'$.coverAssetId') FROM samples WHERE json_extract(payload,'$.coverAssetId') IS NOT NULL")?;
        let ids = query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// Mark cloud sounds that are not in `published` as removed. Downloaded
    /// files stay usable, as with any removed sound.
    pub fn retire_cloud_samples(&self, published: &std::collections::HashSet<String>) -> Result<usize> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let gone: Vec<String> = tx
            .prepare("SELECT id FROM samples WHERE json_extract(payload,'$.source')='cloud' AND COALESCE(json_extract(payload,'$.cloudState'),'')!='removed'")?
            .query_map([], |r| r.get::<_, String>(0))?
            .filter(|id| id.as_ref().map_or(true, |id| !published.contains(id)))
            .collect::<rusqlite::Result<_>>()?;
        for id in &gone {
            tx.execute("UPDATE samples SET payload=json_set(payload,'$.cloudState','removed') WHERE id=?1", [id])?;
        }
        tx.commit()?;
        Ok(gone.len())
    }

    pub fn record(&self, id: &str) -> Result<SampleRecord> {
        use rusqlite::OptionalExtension;
        let db = self.connect()?;
        let (payload,hash,source,root,vault): (String,String,String,String,Option<String>) = db.query_row("SELECT payload,content_hash,source_path,root_id,vault_path FROM samples WHERE id=?1", [id], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).context("Sample not found")?;
        let daw_hash: Option<String> = db.query_row("SELECT sha256 FROM daw_originals WHERE sample_id=?1",
            [id], |r| r.get(0)).optional()?;
        let (hash, source, root, vault) = if let Some(hash) = daw_hash {
            (hash, source, root, vault)
        } else if let Some(canonical) = db
            .query_row(
                "SELECT canonical_id FROM sample_aliases WHERE alias_id=?1",
                [id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            ensure!(canonical != id, "Invalid sample alias");
            let record = self.record(&canonical)?;
            (
                record.hash,
                record.source_path.to_string_lossy().into_owned(),
                record.root_id,
                record.vault_path.map(|p| p.to_string_lossy().into_owned()),
            )
        } else {
            (hash, source, root, vault)
        };
        let mut sample: Sample = serde_json::from_str(&payload)?;
        let vault = vault.map(PathBuf::from);
        sample.ready = vault.as_ref().is_some_and(|p| p.is_file());
        sample.local_available = sample.ready || Path::new(&source).is_file();
        Ok(SampleRecord {
            sample,
            hash,
            source_path: source.into(),
            root_id: root,
            vault_path: vault,
        })
    }
    pub fn resolve_audio(&self, id: &str) -> Result<PathBuf> {
        let record = self.record(id)?;
        if let Some(path) = &record.vault_path {
            if path.is_file() && self.is_vault_path(path)? {
                return Ok(path.canonicalize()?);
            }
        }
        if record.source_path.is_file() {
            let path = record.source_path.canonicalize()?;
            let authorized = if record.sample.source == "demo" {
                path.starts_with(self.config.data_dir.canonicalize()?)
            } else if record.sample.source == "cloud" {
                path.starts_with(self.cache_dir().canonicalize()?) || self.is_vault_path(&path)?
            } else {
                self.root_path(&record.root_id)
                    .is_ok_and(|root| path.starts_with(root))
            };
            ensure!(authorized, "Sample path is outside authorized storage");
            return Ok(path);
        }
        bail!(
            "This sample is not available locally. Reconnect its drive or download it from cloud."
        )
    }
    pub fn is_vault_path(&self, path: &Path) -> Result<bool> {
        let path = path.canonicalize()?;
        let db = self.connect()?;
        let mut stmt = db.prepare("SELECT path FROM storage_roots")?;
        for root in stmt.query_map([], |r| r.get::<_, String>(0))? {
            if Path::new(&root?)
                .canonicalize()
                .is_ok_and(|root| path.starts_with(root))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// WHERE conditions for a library query (shared by search and facets). `skip`
    /// leaves one dimension out so its facet counts show what each option returns.
    fn filter_sql(query: &SearchQuery, skip: Skip) -> (Vec<String>, Vec<Value>) {
        let (mut conditions, mut values) = Self::base_sql(query);
        let (more, more_values) = Self::dimension_sql(query, skip);
        conditions.extend(more);
        values.extend(more_values);
        (conditions, values)
    }

    /// Category filters (instrument, genre, sound types, tag): indexed lookups in
    /// `sample_facets`, no JSON parsing.
    fn dimension_sql(query: &SearchQuery, skip: Skip) -> (Vec<String>, Vec<Value>) {
        let mut conditions: Vec<String> = vec![];
        let mut values: Vec<Value> = vec![];
        let mut add = |condition: &str, value: Value| {
            conditions.push(condition.to_string());
            values.push(value);
        };
        // Instrument and genre match the classified values (an "Other" kick is a
        // Drums sound; "Uncategorized" sounds get their genre from words or pack).
        for (facet, value, skipped) in [("instrument", &query.instrument, skip.instrument), ("genre", &query.genre, skip.genre)] {
            if let Some(v) = value.as_ref().filter(|v| !v.is_empty() && *v != "All" && !skipped) {
                add(&format!("s.id IN (SELECT sample_id FROM sample_facets WHERE facet='{facet}' AND value=?)"), Value::Text(v.clone()));
            }
        }
        if !skip.types {
            for t in query.types.iter().filter(|t| !t.is_empty()) {
                add("s.id IN (SELECT sample_id FROM sample_facets WHERE facet='type' AND value=?)", Value::Text(t.to_lowercase()));
            }
            for t in query.exclude_types.iter().filter(|t| !t.is_empty()) {
                add("s.id NOT IN (SELECT sample_id FROM sample_facets WHERE facet='type' AND value=?)", Value::Text(t.to_lowercase()));
            }
        }
        if let Some(tag) = query.tag.as_ref().filter(|_| !skip.types) {
            if crate::sound_types::is_type(tag) {
                add("s.id IN (SELECT sample_id FROM sample_facets WHERE facet='type' AND value=?)", Value::Text(tag.to_lowercase()));
            } else {
                add("EXISTS(SELECT 1 FROM json_each(s.payload,'$.tags') t WHERE lower(t.value)=lower(?))",Value::Text(tag.clone()));
            }
        }
        (conditions, values)
    }

    /// Every other filter (text, pack, kind, key, BPM, flags, folder…).
    fn base_sql(query: &SearchQuery) -> (Vec<String>, Vec<Value>) {
        // Visibility (owner-hidden, removed from the cloud and not downloaded) is
        // stored at classification time, so the common case never parses JSON.
        // Sounds not classified yet fall back to the payload check, so a lagging or
        // rebuilding classification never hides part of the library.
        let mut conditions = vec!["(s.id IN (SELECT sample_id FROM sample_facets_done WHERE visible=1) OR (NOT EXISTS (SELECT 1 FROM sample_facets_done d WHERE d.sample_id=s.id) AND COALESCE(json_extract(s.payload,'$.ownerHidden'),0)=0 AND NOT (json_extract(s.payload,'$.cloudState')='removed' AND s.vault_path IS NULL)))".to_string()];
        let mut values: Vec<Value> = vec![];
        if let Some(genre) = query.text_genre.as_ref().filter(|g| !g.trim().is_empty()) {
            let phrase = |text: &str| {
                let terms: Vec<String> = text
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|t| !t.is_empty())
                    .take(8)
                    .map(|t| format!("\"{t}\"*"))
                    .collect();
                (!terms.is_empty()).then(|| format!("({})", terms.join(" AND ")))
            };
            let words: Vec<String> = [Some(genre.as_str()), query.text_genre_phrase.as_deref()]
                .into_iter()
                .flatten()
                .filter_map(phrase)
                .collect();
            conditions.push(format!(
                "(s.id IN (SELECT sample_id FROM sample_facets WHERE facet='genre' AND value=?){})",
                if words.is_empty() { "" } else { " OR s.rowid IN (SELECT rowid FROM sample_search WHERE sample_search MATCH ?)" }
            ));
            values.push(Value::Text(genre.clone()));
            if !words.is_empty() {
                values.push(Value::Text(words.join(" OR ")));
            }
        }
        let mut add = |condition: &str, value: Value| {
            conditions.push(condition.to_string());
            values.push(value);
        };
        let terms: Vec<String> = query
            .text
            .split_whitespace()
            // FTS does not index standalone punctuation such as "&" or "-".
            .filter(|term| term.chars().any(char::is_alphanumeric))
            .take(16)
            .map(|term| format!("\"{}\"*", term.replace('"', "\"\"")))
            .collect();
        if !terms.is_empty() {
            add(
                "s.rowid IN (SELECT rowid FROM sample_search WHERE sample_search MATCH ?)",
                Value::Text(terms.join(" AND ")),
            );
        }
        for (field, value) in [
            ("pack", &query.pack),
            ("kind", &query.kind),
            ("key", &query.key),
        ] {
            if let Some(v) = value.as_ref().filter(|v| !v.is_empty() && *v != "All") {
                add(
                    &if field == "pack" {
                        "COALESCE(NULLIF(json_extract(s.payload,'$.packId'),''),json_extract(s.payload,'$.pack'))=?".into()
                    } else {
                        format!("json_extract(s.payload,'$.{field}')=?")
                    },
                    Value::Text(v.clone()),
                );
            }
        }
        if let Some(v) = query.bpm_min {
            if v.is_finite() {
                add("json_extract(s.payload,'$.bpm')>=?", Value::Real(v));
            }
        }
        if let Some(root) = &query.key_root {
            add("replace(replace(replace(replace(replace(json_extract(s.payload,'$.key'),'Db ','C# '),'Eb ','D# '),'Gb ','F# '),'Ab ','G# '),'Bb ','A# ') LIKE ?",Value::Text(format!("{root} %")));
        }
        if let Some(mode) = &query.key_mode {
            add(
                "json_extract(s.payload,'$.key') LIKE ?",
                Value::Text(format!("% {mode}")),
            );
        }
        if let Some(v) = query.bpm_max {
            if v.is_finite() {
                add("json_extract(s.payload,'$.bpm')<=?", Value::Real(v));
            }
        }
        if let Some(id) = &query.category_id {
            add(
                "EXISTS(SELECT 1 FROM json_each(s.payload,'$.categoryIds') c WHERE c.value=?)",
                Value::Text(id.clone()),
            );
        }
        if query.downloaded {
            conditions.push("s.vault_path IS NOT NULL".into());
        }
        if query.hide_demo {
            conditions.push("json_extract(s.payload,'$.source')!='demo'".into());
        }
        if query.favorites {
            conditions.push("json_extract(s.payload,'$.favorite')=1".into());
        }
        if let Some(id) = &query.collection_id {
            conditions.push(
                "s.id IN (SELECT sample_id FROM collection_samples WHERE collection_id=?)".into(),
            );
            values.push(Value::Text(id.clone()));
        }
        if !query.ids.is_empty() {
            let ids: Vec<&String> = query.ids.iter().take(200).collect();
            conditions.push(format!("s.id IN ({})", vec!["?"; ids.len()].join(",")));
            values.extend(ids.into_iter().map(|id| Value::Text(id.clone())));
        }
        if let Some(path) = query.folder_path.as_ref().filter(|p| !p.is_empty()) {
            conditions.push("(json_extract(s.payload,'$.folderPath')=? OR substr(json_extract(s.payload,'$.folderPath'),1,length(?)+1)=? || '/')".into());
            for _ in 0..3 {
                values.push(Value::Text(path.clone()));
            }
        }
        crate::project_match::conditions(query, &mut conditions, &mut values);
        (conditions, values)
    }

    /// Classify small batches inline. A search can read the previous index while
    /// a large batch or catalog sync holds the write lock.
    fn ensure_facets(&self, db: &Connection) -> Result<usize> {
        self.classify_facets(db, false)
    }

    /// The desktop sync worker prepares the facet index for large catalog changes.
    pub fn with_background_facets(mut self) -> Self {
        self.background_facets = true;
        self
    }

    /// Finish pending classification before the desktop refreshes the library.
    pub fn classify_pending(&self) -> Result<usize> {
        let db = self.connect()?;
        self.classify_facets(&db, true)
    }

    /// Classify sounds marked dirty (new or changed), everything again when the
    /// vocabulary version changes. A sound whose classification inputs did not
    /// change is skipped. Only one thread classifies at a time.
    fn classify_facets(&self, db: &Connection, wait: bool) -> Result<usize> {
        use rusqlite::OptionalExtension;
        const INLINE_LIMIT: i64 = 1500;
        static RUNNING: std::sync::OnceLock<Mutex<HashMap<PathBuf, std::sync::Arc<Mutex<()>>>>> = std::sync::OnceLock::new();
        let interactive = self.background_facets && !wait;
        let lock = RUNNING
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(self.db_path.clone())
            .or_default()
            .clone();
        let _guard = if wait {
            lock.lock().unwrap_or_else(|e| e.into_inner())
        } else {
            let Ok(guard) = lock.try_lock() else { return Ok(0) };
            guard
        };
        let version = crate::sound_types::TAXONOMY_VERSION.to_string();
        let stored: Option<String> = db.query_row("SELECT value FROM settings WHERE key='sample_facets_version'", [], |r| r.get(0)).optional()?;
        let full = stored.as_deref() != Some(version.as_str())
            || (db.query_row("SELECT NOT EXISTS(SELECT 1 FROM sample_facets_done)", [], |r| r.get::<_, bool>(0))?
                && db.query_row("SELECT EXISTS(SELECT 1 FROM samples)", [], |r| r.get::<_, bool>(0))?);
        // Steady state: nothing changed since the last call → one indexed lookup.
        if !full && !db.query_row("SELECT EXISTS(SELECT 1 FROM sample_facets_dirty)", [], |r| r.get::<_, bool>(0))? {
            return Ok(0);
        }
        if interactive {
            let source = if full { "samples" } else { "sample_facets_dirty" };
            let sql = format!("SELECT EXISTS(SELECT 1 FROM {source} LIMIT 1 OFFSET ?1)");
            if db.query_row(&sql, [INLINE_LIMIT], |row| row.get::<_, bool>(0))? {
                return Ok(0);
            }
            db.busy_timeout(std::time::Duration::from_millis(200))?;
        }
        // Take the write lock up front: a search gives up after 200 ms (a sync is
        // writing) instead of stalling for the full busy timeout.
        let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate);
        if interactive {
            db.busy_timeout(std::time::Duration::from_secs(8))?;
        }
        let tx = match tx {
            Ok(tx) => tx,
            Err(rusqlite::Error::SqliteFailure(e, _))
                if interactive && matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) =>
            {
                return Ok(0);
            }
            Err(e) => return Err(e.into()),
        };
        if full {
            tx.execute_batch("DELETE FROM sample_facets; DELETE FROM sample_facets_done; DELETE FROM sample_facets_dirty; INSERT INTO sample_facets_dirty SELECT id FROM samples;")?;
            tx.execute("INSERT INTO settings VALUES('sample_facets_version',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [&version])?;
        }
        let mut changed = 0;
        {
            let mut read = tx.prepare(
                "SELECT s.id, COALESCE(json_extract(s.payload,'$.name'),''), COALESCE(json_extract(s.payload,'$.folderPath'),''),
                        COALESCE(json_extract(s.payload,'$.tags'),'[]'), COALESCE(json_extract(s.payload,'$.pack'),''),
                        COALESCE(json_extract(s.payload,'$.packSeriesName'),''), COALESCE(json_extract(s.payload,'$.packProduct'),''),
                        COALESCE(json_extract(s.payload,'$.instrument'),''), COALESCE(json_extract(s.payload,'$.genre'),''),
                        (COALESCE(json_extract(s.payload,'$.ownerHidden'),0)=0 AND NOT (json_extract(s.payload,'$.cloudState')='removed' AND s.vault_path IS NULL)),
                        COALESCE(NULLIF(json_extract(s.payload,'$.packId'),''),json_extract(s.payload,'$.pack'),''),
                        d.input, COALESCE(NULLIF(json_extract(s.payload,'$.packGenre'),''),
                            CASE WHEN json_extract(s.payload,'$.source')='cloud' THEN json_extract(s.payload,'$.genre') END, '')
                 FROM sample_facets_dirty x JOIN samples s ON s.id=x.sample_id LEFT JOIN sample_facets_done d ON d.sample_id=s.id",
            )?;
            let mut clear = tx.prepare("DELETE FROM sample_facets WHERE sample_id=?1")?;
            let mut facet = tx.prepare("INSERT OR IGNORE INTO sample_facets(sample_id,facet,value) VALUES(?1,?2,?3)")?;
            let mut done = tx.prepare("INSERT OR REPLACE INTO sample_facets_done(sample_id, visible, input, pack) VALUES(?1, ?2, ?3, ?4)")?;
            let mut rows = read.query([])?;
            while let Some(r) = rows.next()? {
                let id: String = r.get(0)?;
                let packs = [r.get::<_, String>(4)?, r.get::<_, String>(5)?, r.get::<_, String>(6)?];
                let raw_tags: String = r.get(3)?;
                let (name, folder, instrument, genre) = (r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(7)?, r.get::<_, String>(8)?);
                let visible: bool = r.get(9)?;
                let pack_key: String = r.get(10)?;
                let pack_genre: String = r.get(12)?;
                let input = {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    (&name, &folder, &raw_tags, &packs, &instrument, &genre, &pack_genre, visible, &pack_key, crate::sound_types::TAXONOMY_VERSION).hash(&mut h);
                    format!("{:016x}", h.finish())
                };
                if r.get::<_, Option<String>>(11)?.as_deref() == Some(input.as_str()) {
                    continue; // e.g. a favourite or waveform update: categories unchanged
                }
                let pack_names: Vec<&str> = packs.iter().map(String::as_str).filter(|p| !p.is_empty()).collect();
                // The pack title is also a tag; it is not a folder name.
                let tags: Vec<String> = serde_json::from_str::<Vec<String>>(&raw_tags)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|t| !packs.iter().any(|p| p.eq_ignore_ascii_case(t)))
                    .collect();
                let c = crate::sound_types::classify(&crate::sound_types::SoundInfo {
                    name: &name, folder_path: &folder, tags: &tags, pack_names: &pack_names, instrument: &instrument, genre: &genre, pack_genre: &pack_genre,
                });
                clear.execute([&id])?;
                if let Some(i) = &c.instrument {
                    facet.execute(params![id, "instrument", i])?;
                }
                for t in &c.types {
                    facet.execute(params![id, "type", t])?;
                }
                for g in &c.genres {
                    facet.execute(params![id, "genre", g])?;
                }
                done.execute(params![id, visible, input, pack_key])?;
                changed += 1;
            }
        }
        tx.execute("DELETE FROM sample_facets_dirty", [])?;
        if changed > 0 {
            tx.execute("INSERT INTO settings VALUES('sample_facets_generation','1') ON CONFLICT(key) DO UPDATE SET value=CAST(value AS INTEGER)+1", [])?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// The in-memory category index for this library, rebuilt only after the
    /// classification changed (counting 21k sounds then takes about a millisecond).
    fn facet_index(&self, db: &Connection) -> Result<std::sync::Arc<FacetIndex>> {
        use rusqlite::OptionalExtension;
        static CACHE: std::sync::OnceLock<Mutex<HashMap<PathBuf, (String, std::sync::Arc<FacetIndex>)>>> = std::sync::OnceLock::new();
        let generation: String = db
            .query_row("SELECT value FROM settings WHERE key='sample_facets_generation'", [], |r| r.get(0))
            .optional()?
            .unwrap_or_default();
        let cache = CACHE.get_or_init(Default::default);
        if let Some((g, index)) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&self.db_path) {
            if *g == generation {
                return Ok(index.clone());
            }
        }
        let index = std::sync::Arc::new(FacetIndex::load(db)?);
        cache.lock().unwrap_or_else(|e| e.into_inner()).insert(self.db_path.clone(), (generation, index.clone()));
        Ok(index)
    }

    /// What each pack is, inferred from its classified sounds (updates itself as
    /// sounds are classified, so new packs are categorised automatically):
    /// every genre held by at least 20% of the pack's sounds (most common first,
    /// at most 3) and the dominant instrument with its share.
    pub fn pack_profiles(&self) -> Result<HashMap<String, PackProfile>> {
        let db = self.connect()?;
        self.ensure_facets(&db)?;
        let index = self.facet_index(&db)?;
        // Counted in memory from the category index (no JSON scan of every sound).
        let mut sizes: HashMap<&str, u64> = HashMap::new();
        let mut genres: HashMap<&str, HashMap<u16, u64>> = HashMap::new();
        let mut instruments: HashMap<&str, HashMap<u16, u64>> = HashMap::new();
        for i in 0..index.ids.len() {
            let pack = index.pack[i].as_str();
            if pack.is_empty() || !index.visible[i] {
                continue;
            }
            *sizes.entry(pack).or_default() += 1;
            for &g in &index.genres[i] {
                *genres.entry(pack).or_default().entry(g).or_default() += 1;
            }
            if let Some(v) = index.instrument[i] {
                *instruments.entry(pack).or_default().entry(v).or_default() += 1;
            }
        }
        let ranked = |m: Option<&HashMap<u16, u64>>| -> Vec<(String, u64)> {
            let mut v: Vec<(String, u64)> = m.into_iter().flatten().map(|(k, n)| (index.values[*k as usize].clone(), *n)).collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            v
        };
        Ok(sizes
            .iter()
            .map(|(pack, size)| {
                let size = (*size).max(1);
                let g = ranked(genres.get(pack));
                let ins = ranked(instruments.get(pack));
                let profile = PackProfile {
                    genres: g.into_iter().filter(|(_, n)| n * 5 >= size).take(3).map(|(g, _)| g).collect(),
                    instrument: ins.first().map(|(i, n)| (i.clone(), *n as f64 / size as f64)),
                };
                (pack.to_string(), profile)
            })
            .collect())
    }

    /// Splice-style facets for the current query, each counted over what the other
    /// filters return: instruments with their sound types, genres, and the tag cloud.
    ///
    /// Tag-cloud rules: a chip must narrow the list (at least max(3, 0.5%) of the
    /// results and at most 80%), never repeats the active instrument, and chips are
    /// ranked by information value `n·ln(total/n)`. Active (included or excluded)
    /// chips always come first so they can be turned off.
    pub fn smart_facets(&self, query: &SearchQuery) -> Result<SmartFacets> {
        let db = self.connect()?;
        self.ensure_facets(&db)?;
        let index = self.facet_index(&db)?;
        // Non-category filters (text, pack, BPM, key…) come from SQL only when set.
        let (base, base_values) = Self::base_sql(query);
        let allowed: Option<std::collections::HashSet<String>> = if base.len() > 1 {
            let mut statement = db.prepare(&format!("SELECT s.id FROM samples s WHERE {}", base.join(" AND ")))?;
            let ids = statement.query_map(params_from_iter(base_values.iter()), |r| r.get::<_, String>(0))?.collect::<Result<_, _>>()?;
            Some(ids)
        } else {
            None
        };
        let candidates: Vec<usize> = (0..index.ids.len())
            .filter(|&i| index.visible[i] && allowed.as_ref().is_none_or(|a| a.contains(&index.ids[i])))
            .collect();
        let want = |facet: &str, name: &Option<String>| name.as_deref().filter(|v| !v.is_empty() && *v != "All").map(|v| index.value_id(facet, v));
        let instrument_filter = want("instrument", &query.instrument);
        let genre_filter = want("genre", &query.genre);
        let mut include: Vec<Option<u16>> = query.types.iter().map(|t| index.value_id("type", t)).collect();
        include.extend(query.tag.iter().filter(|t| crate::sound_types::is_type(t)).map(|t| index.value_id("type", t)));
        let exclude: Vec<Option<u16>> = query.exclude_types.iter().map(|t| index.value_id("type", t)).collect();
        // A filter value nobody has (None) matches nothing.
        let passes = |i: usize, skip: Skip| -> bool {
            (skip.instrument || instrument_filter.is_none_or(|v| v.is_some() && index.instrument[i] == v))
                && (skip.genre || genre_filter.is_none_or(|v| v.is_some_and(|v| index.genres[i].contains(&v))))
                && (skip.types
                    || (include.iter().all(|v| v.is_some_and(|v| index.types[i].contains(&v)))
                        && exclude.iter().all(|v| v.is_none_or(|v| !index.types[i].contains(&v)))))
        };
        let mut instrument_counts: HashMap<u16, u64> = HashMap::new();
        // Counted per instrument: picking a type in the menu also picks its
        // instrument, so an 808 filed under Drums must not count under Bass.
        let mut parent_type_counts: HashMap<(u16, u16), u64> = HashMap::new();
        let mut genre_counts: HashMap<u16, u64> = HashMap::new();
        let mut chip_counts: HashMap<u16, u64> = HashMap::new();
        let mut total = 0u64;
        let by_parent = Skip { instrument: true, types: true, genre: false };
        for &i in &candidates {
            if passes(i, by_parent) {
                if let Some(v) = index.instrument[i] {
                    *instrument_counts.entry(v).or_default() += 1;
                    for &t in &index.types[i] {
                        *parent_type_counts.entry((v, t)).or_default() += 1;
                    }
                }
            }
            if passes(i, Skip { genre: true, ..Skip::default() }) {
                for &g in &index.genres[i] {
                    *genre_counts.entry(g).or_default() += 1;
                }
            }
            // Choosing a chip replaces the chosen ones but keeps what is excluded.
            let kept = exclude.iter().all(|v| v.is_none_or(|v| !index.types[i].contains(&v)));
            if kept && passes(i, Skip { types: true, ..Skip::default() }) {
                total += 1;
                for &t in &index.types[i] {
                    *chip_counts.entry(t).or_default() += 1;
                }
            }
        }
        let named = |m: HashMap<u16, u64>| -> Vec<(String, u64)> { m.into_iter().map(|(k, n)| (index.values[k as usize].clone(), n)).collect() };
        let mut instruments: Vec<InstrumentFacet> = instrument_counts
            .into_iter()
            .map(|(id, count)| {
                let value = index.values[id as usize].clone();
                let mut types: Vec<FacetValue> = parent_type_counts
                    .iter()
                    .filter(|((parent, _), _)| *parent == id)
                    .map(|((_, t), n)| FacetValue { value: index.values[*t as usize].clone(), count: *n })
                    .filter(|t| crate::sound_types::parent_of(&t.value).is_some_and(|p| p.eq_ignore_ascii_case(&value)))
                    .collect();
                types.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
                InstrumentFacet { value, count, types }
            })
            .collect();
        instruments.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
        let mut genres: Vec<FacetValue> = named(genre_counts).into_iter().map(|(value, count)| FacetValue { value, count }).collect();
        genres.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
        let chip_counts = named(chip_counts);
        let instrument = query.instrument.as_deref().unwrap_or("").to_lowercase();
        let active: Vec<(String, &'static str)> = query
            .types
            .iter()
            .map(|t| (t.to_lowercase(), "include"))
            .chain(query.exclude_types.iter().map(|t| (t.to_lowercase(), "exclude")))
            .chain(query.tag.iter().filter(|t| crate::sound_types::is_type(t)).map(|t| (t.to_lowercase(), "include")))
            .collect();
        let minimum = 3u64.max(total / 200);
        let mut ranked: Vec<(f64, Chip)> = chip_counts
            .into_iter()
            .filter_map(|(value, count)| {
                let state = active.iter().find(|(t, _)| *t == value).map(|(_, s)| *s);
                let same_as_instrument = value == instrument || (instrument == "keys" && value == "piano") || instrument.trim_end_matches('s') == value;
                let narrows = count >= minimum && count * 5 <= total * 4;
                if state.is_none() && (!narrows || same_as_instrument) {
                    return None;
                }
                let score = if state.is_some() { f64::INFINITY } else { count as f64 * (total as f64 / count as f64).ln() };
                Some((score, Chip { value, count, state: state.unwrap_or("") }))
            })
            .collect();
        // Excluded chips have no matches among the results; still show them.
        for (value, state) in &active {
            if !ranked.iter().any(|(_, c)| &c.value == value) {
                ranked.push((f64::INFINITY, Chip { value: value.clone(), count: 0, state }));
            }
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.value.cmp(&b.1.value)));
        let chips = ranked.into_iter().take(12).map(|(_, c)| c).collect();
        Ok(SmartFacets { total, instruments, genres, chips })
    }

    /// One page of results (at most [`MAX_PAGE`] rows) and the full count.
    /// Callers read a longer list page by page with `offset`.
    pub fn search(&self, query: &SearchQuery) -> Result<SearchResult> {
        let db = self.connect()?;
        self.ensure_facets(&db)?;
        let (conditions, values) = Self::filter_sql(query, Skip::default());
        let mut values = values;
        let where_sql = conditions.join(" AND ");
        let total: u64 = db.query_row(
            &format!("SELECT count(*) FROM samples s WHERE {where_sql}"),
            params_from_iter(values.iter()),
            |row| row.get(0),
        )?;
        let closest = crate::project_match::closest_first(query).filter(|_| query.sort.as_deref() == Some("match"));
        let sort = match query.sort.as_deref() {
            Some("match") if closest.is_some() => closest.as_deref().unwrap_or_default(),
            Some("name") => "json_extract(s.payload,'$.name') COLLATE NOCASE",
            Some("bpm") => "json_extract(s.payload,'$.bpm')",
            Some("duration") => "json_extract(s.payload,'$.duration')",
            _ => "json_extract(s.payload,'$.createdAt') DESC,s.id",
        };
        let index = match query.sort.as_deref() {
            // No index holds the distance to a project's tempo.
            Some("match") if closest.is_some() => "",
            Some("name") => "INDEXED BY sample_name_idx",
            Some("bpm") => "INDEXED BY sample_bpm_idx",
            Some("duration") => "INDEXED BY sample_duration_idx",
            _ => "INDEXED BY sample_recent_idx",
        };
        values.push(Value::Integer(
            query.limit.unwrap_or(100).clamp(1, MAX_PAGE) as i64
        ));
        values.push(Value::Integer(query.offset.min(10_000_000) as i64));
        let mut stmt = db.prepare(&format!("SELECT s.payload,s.source_path,s.vault_path FROM samples s {index} WHERE {where_sql} ORDER BY {sort} LIMIT ? OFFSET ?"))?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut samples = vec![];
        for row in rows {
            let (payload, source, vault) = row?;
            let mut sample: Sample = serde_json::from_str(&payload)?;
            sample.ready = vault.as_ref().is_some_and(|p| Path::new(p).is_file());
            sample.local_available = sample.ready || Path::new(&source).is_file();
            samples.push(sample);
        }
        Ok(SearchResult { samples, total })
    }

    /// The packs with the most sounds for this search, whatever pack is open.
    pub fn matching_packs(&self, query: &SearchQuery) -> Result<Vec<PackCount>> {
        let db = self.connect()?;
        self.ensure_facets(&db)?;
        let query = SearchQuery { pack: None, folder_path: None, ..query.clone() };
        let (conditions, values) = Self::filter_sql(&query, Skip::default());
        let mut stmt = db.prepare(&format!(
            "SELECT COALESCE(NULLIF(json_extract(s.payload,'$.packId'),''),json_extract(s.payload,'$.pack')) p,count(*) n FROM samples s WHERE {} GROUP BY p HAVING p IS NOT NULL ORDER BY n DESC,p LIMIT 6",
            conditions.join(" AND ")
        ))?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |r| Ok(PackCount { id: r.get(0)?, count: r.get(1)? }))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn update(&self, id: &str, patch: SamplePatch) -> Result<Sample> {
        let mut sample = self.record(id)?.sample;
        apply_patch(&mut sample, patch)?;
        self.connect()?.execute(
            "UPDATE samples SET payload=?1 WHERE id=?2",
            params![serde_json::to_string(&sample)?, id],
        )?;
        Ok(sample)
    }
    pub fn favorite(&self, id: &str) -> Result<bool> {
        let mut sample = self.record(id)?.sample;
        sample.favorite = !sample.favorite;
        self.connect()?.execute(
            "UPDATE samples SET payload=?1 WHERE id=?2",
            params![serde_json::to_string(&sample)?, id],
        )?;
        Ok(sample.favorite)
    }
    pub fn collections(&self) -> Result<Vec<Collection>> {
        let db = self.connect()?;
        let mut stmt = db.prepare("SELECT c.id,c.name,c.color,count(cs.sample_id) FROM collections c LEFT JOIN collection_samples cs ON cs.collection_id=c.id GROUP BY c.id ORDER BY c.name")?;
        let rows = stmt.query_map([], |r| {
            Ok(Collection {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                count: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub fn create_collection(&self, name: &str) -> Result<Collection> {
        validate_text(name, 80)?;
        let c = Collection {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.trim().into(),
            count: 0,
            color: "mint".into(),
        };
        self.connect()?.execute(
            "INSERT INTO collections VALUES(?1,?2,?3)",
            params![c.id, c.name, c.color],
        )?;
        Ok(c)
    }
    pub fn collection_add(&self, collection: &str, sample: &str) -> Result<()> {
        self.connect()?.execute(
            "INSERT OR IGNORE INTO collection_samples VALUES(?1,?2)",
            params![collection, sample],
        )?;
        Ok(())
    }
    pub fn collection_remove(&self, collection: &str, sample: &str) -> Result<()> {
        self.connect()?.execute(
            "DELETE FROM collection_samples WHERE collection_id=?1 AND sample_id=?2",
            params![collection, sample],
        )?;
        Ok(())
    }

    pub fn prepare(&self, id: &str, spec: &RenderSpec) -> Result<PreparedSample> {
        use rusqlite::OptionalExtension;
        spec.validate()?;
        let record = self.record(id)?;
        let modified = spec.semitones.abs() > 0.00001
            || spec.reverse
            || (spec.gain - 1.0).abs() > 0.00001
            || spec
                .tempo
                .zip(record.sample.bpm)
                .is_some_and(|(a, b)| (a - b).abs() > 0.00001);
        let spec_json = serde_json::to_string(&(
            "samplevault-render-v2-exact-filename",
            &record.hash,
            record.sample.bpm,
            spec,
        ))?;
        let key = hex::encode(Sha256::digest(spec_json.as_bytes()));
        let existing: Option<(String,String,u64,f64)> = self.connect()?.query_row("SELECT path,sha256,bytes,duration FROM prepared WHERE sample_id=?1 AND spec_key=?2", params![id,key], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        if let Some((path, hash, bytes, duration)) = existing {
            if Path::new(&path).is_file()
                && (modified || Path::new(&path).file_name() == Some(std::ffi::OsStr::new(&record.sample.filename)))
                && self.is_vault_path(Path::new(&path))?
                && hash_file(Path::new(&path))? == hash
            {
                return Ok(PreparedSample {
                    sample_id: id.into(),
                    path,
                    sha256: hash,
                    bytes,
                    duration,
                    spec: spec.clone(),
                });
            }
        }
        let source = self.resolve_audio(id)?;
        ensure!(
            hash_file(&source)? == record.hash,
            "Source file changed since import. Import the folder again before exporting."
        );
        let ext = if modified {
            "wav".into()
        } else {
            source
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase()
        };
        let object_key = if modified { &key } else { &record.hash };
        let root = self.vault_root()?;
        fs::create_dir_all(&root)?;
        let object = root.join(&object_key[..2]).join(object_key).join(hex::encode(Sha256::digest(id.as_bytes())));
        fs::create_dir_all(&object)?;
        ensure!(
            object.canonicalize()?.starts_with(root.canonicalize()?),
            "Vault directory escapes its storage root"
        );
        // Internal identity belongs in the directory, never in the DAW basename.
        let original = &record.sample.filename;
        ensure!(!original.is_empty() && original != "." && original != ".."
            && !original.contains(['/', '\\', '\0'])
            && !original.chars().any(char::is_control), "Source filename cannot be represented safely");
        let filename = if modified {
            Path::new(original).with_extension(&ext).file_name().context("Invalid source filename")?.to_owned()
        } else { std::ffi::OsString::from(original) };
        let target = object.join(filename);
        let temporary = object.join(format!(".{}.partial", uuid::Uuid::new_v4()));
        let estimated = if modified {
            (record.sample.duration
                * record.sample.sample_rate as f64
                * record.sample.channels as f64
                * 4.0
                * 8.0)
                .ceil() as u64
        } else {
            record.sample.bytes
        };
        self.ensure_space(&root, estimated)?;
        let result: Result<f64> = (|| {
            let duration = if modified {
                let rendered = audio::render(&audio::decode(&source)?, record.sample.bpm, spec)?;
                let duration = rendered.duration();
                audio::write_wav(&temporary, &rendered)?;
                duration
            } else {
                atomic_copy_to(&source, &temporary)?;
                ensure!(
                    hash_file(&temporary)? == record.hash,
                    "Source changed while copying; no DAW file was created"
                );
                record.sample.duration
            };
            if target.exists() {
                ensure!(
                    hash_file(&target)? == hash_file(&temporary)?,
                    "An existing DAW asset has different content; it was preserved"
                );
                fs::remove_file(&temporary)?;
            } else {
                fs::rename(&temporary, &target)?;
                // Directory fsync makes the rename durable on Unix; Windows cannot
                // open a directory as a file.
                #[cfg(unix)]
                File::open(&object)?.sync_all()?;
            }
            Ok(duration)
        })();
        let duration = match result {
            Ok(v) => v,
            Err(e) => {
                let _ = fs::remove_file(&temporary);
                return Err(e);
            }
        };
        let hash = hash_file(&target)?;
        let bytes = fs::metadata(&target)?.len();
        let db = self.connect()?;
        db.execute("INSERT INTO prepared VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(sample_id,spec_key) DO UPDATE SET path=excluded.path,sha256=excluded.sha256,bytes=excluded.bytes,duration=excluded.duration",params![id,key,target.to_string_lossy(),hash,bytes as i64,duration])?;
        if !modified {
            db.execute(
                "UPDATE samples SET vault_path=?1 WHERE id=?2",
                params![target.to_string_lossy(), id],
            )?;
        }
        Ok(PreparedSample {
            sample_id: id.into(),
            path: target.to_string_lossy().into_owned(),
            sha256: hash,
            bytes,
            duration,
            spec: spec.clone(),
        })
    }

    /// Sounds saved into the library: keeps the free space the user chose in
    /// Settings (default 10 GB), so a big download never fills the disk.
    pub fn ensure_space(&self, directory: &Path, bytes: u64) -> Result<()> {
        let minimum = if self.config.min_free_bytes == 0 {
            0
        } else {
            self.settings()?.min_free_gb as u64 * GB
        };
        enough_space(fs2::available_space(directory)?, bytes, minimum)
    }
    /// The app's own small files (AI models, preview cache): only a small
    /// margin is kept. The library reserve is about big downloads; applying it
    /// here made a computer with a few GB free unable to install a model or
    /// cache a preview at all.
    pub fn ensure_room(&self, directory: &Path, bytes: u64) -> Result<()> {
        let minimum = if self.config.min_free_bytes == 0 { 0 } else { APP_DATA_RESERVE };
        enough_space(fs2::available_space(directory)?, bytes, minimum)
    }
    pub fn clear_cache(&self) -> Result<u64> {
        let root = self.cache_dir();
        let mut removed = 0;
        for entry in fs::read_dir(&root)? {
            let path = entry?.path();
            if path.is_file() || path.is_symlink() {
                removed += fs::symlink_metadata(&path)?.len();
                fs::remove_file(path)?;
            } else if path.is_dir() {
                removed += dir_size(&path);
                fs::remove_dir_all(path)?;
            }
        }
        Ok(removed)
    }
    pub fn stats(&self) -> Result<LibraryStats> {
        let db = self.connect()?;
        let (samples,favorites,packs,total_bytes,demo_samples):(u64,u64,u64,u64,u64) = db.query_row("SELECT count(*),coalesce(sum(json_extract(payload,'$.favorite')),0),count(DISTINCT COALESCE(NULLIF(json_extract(payload,'$.packId'),''),json_extract(payload,'$.pack'))),coalesce(sum(source_size),0),coalesce(sum(json_extract(payload,'$.source')='demo'),0) FROM samples",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
        let vault_bytes: u64 =
            db.query_row("SELECT COALESCE(SUM(bytes),0) FROM (SELECT path,bytes FROM prepared UNION SELECT path,bytes FROM daw_originals)", [], |r| {
                r.get(0)
            })?;
        let root = self.vault_root()?;
        Ok(LibraryStats {
            samples,
            favorites,
            packs,
            total_bytes,
            vault_bytes,
            cache_bytes: dir_size(&self.cache_dir()),
            staging_bytes: dir_size(&root.join(".incoming")),
            free_bytes: fs2::available_space(&root).unwrap_or(0),
            vault_path: root.to_string_lossy().into_owned(),
            demo_samples,
        })
    }
    pub fn backup(&self) -> Result<PathBuf> {
        let dir = self.config.data_dir.join("backups");
        fs::create_dir_all(&dir)?;
        let path = dir.join("library-snapshot.sqlite");
        self.connect()?
            .backup(rusqlite::DatabaseName::Main, &path, None)?;
        Ok(path)
    }
    pub fn stack(&self) -> Result<Stack> {
        Ok(self
            .get_value("current_stack")?
            .map(|v| serde_json::from_str(&v))
            .transpose()?
            .unwrap_or_default())
    }
    pub fn save_stack(&self, stack: &Stack) -> Result<()> {
        ensure!(
            stack.tracks.len() <= 8,
            "A stack can contain up to eight tracks"
        );
        ensure!(
            stack.tempo.is_finite() && (20.0..=400.0).contains(&stack.tempo),
            "Invalid stack tempo"
        );
        ensure!((1..=16).contains(&stack.bars), "Choose 1–16 bars");
        validate_text(&stack.name, 100)?;
        for track in &stack.tracks {
            ensure!(
                track.volume.is_finite() && (0.0..=1.5).contains(&track.volume),
                "Invalid track volume"
            );
            ensure!(
                track.semitones.is_finite() && (-24.0..=24.0).contains(&track.semitones),
                "Invalid track pitch"
            );
            self.record(&track.sample_id)?;
        }
        self.set_value("current_stack", &serde_json::to_string(stack)?)
    }
    pub fn generate_stack(&self, tempo: f64, key: &str, genre: Option<String>) -> Result<Stack> {
        use rand::seq::SliceRandom;
        let pool = self
            .search(&SearchQuery {
                genre,
                limit: Some(200),
                ..Default::default()
            })?
            .samples;
        let mut rng = rand::thread_rng();
        let mut tracks = vec![];
        for group in [
            "Drums",
            "Bass",
            "Synth",
            "Keys",
            "Guitar",
            "Vocals",
            "Percussion",
            "FX",
        ] {
            let matches: Vec<&Sample> = pool
                .iter()
                .filter(|s| {
                    s.instrument == group
                        && s.local_available
                        && s.bpm.is_none_or(|b| (0.5..=2.0).contains(&(tempo / b)))
                })
                .collect();
            if let Some(sample) = matches.choose(&mut rng) {
                tracks.push(StackTrack {
                    sample_id: sample.id.clone(),
                    volume: if group == "Drums" { 0.8 } else { 0.55 },
                    muted: false,
                    solo: false,
                    semitones: key_semitones(sample.key.as_deref(), Some(key)) as f32,
                });
            }
        }
        ensure!(
            !tracks.is_empty(),
            "Import some playable sounds before generating a stack"
        );
        let stack = Stack {
            name: "New idea".into(),
            tempo,
            key: key.into(),
            bars: 4,
            tracks,
        };
        self.save_stack(&stack)?;
        Ok(stack)
    }
    pub fn render_stack(
        &self,
        stack: &Stack,
    ) -> Result<(audio::Audio, Vec<(String, audio::Audio)>)> {
        self.save_stack(stack)?;
        let rate = 48000;
        let frames = (stack.bars as f64 * 4.0 * 60.0 / stack.tempo * rate as f64).round() as usize;
        ensure!(
            frames * 2 <= audio::MAX_SAMPLES,
            "Stack is too long to render safely"
        );
        let mut mix = vec![0.0_f32; frames * 2];
        let solo = stack.tracks.iter().any(|t| t.solo);
        let mut stems = vec![];
        for (index, track) in stack.tracks.iter().enumerate() {
            if track.muted || (solo && !track.solo) {
                continue;
            }
            let record = self.record(&track.sample_id)?;
            let original = audio::decode(&self.resolve_audio(&track.sample_id)?)?;
            let rendered = audio::render(
                &original,
                record.sample.bpm,
                &RenderSpec {
                    tempo: Some(stack.tempo),
                    semitones: track.semitones,
                    gain: 1.0,
                    reverse: false,
                },
            )?;
            let rendered = audio::resample_stereo(&rendered, rate);
            let mut stem = vec![0.0_f32; frames * 2];
            let oneshot = record.sample.kind == "One-shot";
            let repeat = if oneshot {
                (60.0 / stack.tempo * rate as f64).round() as usize * 2
            } else {
                rendered.samples.len()
            };
            for start in (0..stem.len()).step_by(repeat.max(2)) {
                for (dest, &v) in stem[start..].iter_mut().zip(&rendered.samples) {
                    *dest += v * track.volume;
                }
            }
            for (dest, &v) in mix.iter_mut().zip(&stem) {
                *dest += v;
            }
            stems.push((
                format!("{:02}_{}", index + 1, safe_filename(&record.sample.name)),
                audio::Audio {
                    samples: stem,
                    sample_rate: rate,
                    channels: 2,
                },
            ));
        }
        let peak = mix.iter().fold(0.0_f32, |a, v| a.max(v.abs()));
        if peak > 0.98 {
            for v in &mut mix {
                *v *= 0.98 / peak;
            }
        }
        Ok((
            audio::Audio {
                samples: mix,
                sample_rate: rate,
                channels: 2,
            },
            stems,
        ))
    }
    pub fn similar(&self, id: &str, limit: usize) -> Result<Vec<Sample>> {
        let reference = self.record(id)?.sample;
        let db = self.connect()?;
        let mut stmt =
            db.prepare("SELECT id,json_extract(payload,'$.features') FROM samples WHERE id!=?1")?;
        let mut ranked = vec![];
        for row in stmt.query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (candidate, features) = row?;
            let features: Vec<f32> = serde_json::from_str(&features)?;
            ranked.push((audio::cosine(&reference.features, &features), candidate));
        }
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        ranked
            .into_iter()
            .take(limit.min(100))
            .map(|(_, id)| Ok(self.record(&id)?.sample))
            .collect()
    }
}

pub fn hash_file(path: &Path) -> Result<String> {
    let mut input = File::open(path)?;
    let mut digest = Sha256::new();
    let mut chunk = vec![0_u8; 1024 * 1024];
    loop {
        let size = input.read(&mut chunk)?;
        if size == 0 {
            break;
        }
        digest.update(&chunk[..size]);
    }
    Ok(hex::encode(digest.finalize()))
}
pub fn atomic_copy_to(source: &Path, target: &Path) -> Result<()> {
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    std::io::copy(&mut input, &mut output)?;
    output.flush()?;
    output.sync_all()?;
    Ok(())
}
pub fn safe_filename(input: &str) -> String {
    let stem = Path::new(input)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    let name: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(90)
        .collect();
    if name.is_empty() {
        "sample".into()
    } else {
        name
    }
}
fn dir_size(path: &Path) -> u64 {
    WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}
fn looks_cloud_managed(path: &Path) -> bool {
    let p = path.to_string_lossy().to_lowercase();
    [
        "/cloudstorage/",
        "/mobile documents/",
        "/dropbox/",
        "/onedrive/",
        "/google drive/",
    ]
    .iter()
    .any(|v| p.contains(v))
}
pub fn validate_text(value: &str, max: usize) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.chars().count() <= max
            && !value.chars().any(char::is_control),
        "Text must contain 1–{max} printable characters"
    );
    Ok(())
}
fn apply_patch(sample: &mut Sample, patch: SamplePatch) -> Result<()> {
    for (target, value, max) in [
        (&mut sample.name, patch.name, 160),
        (&mut sample.pack, patch.pack, 120),
        (&mut sample.instrument, patch.instrument, 60),
        (&mut sample.genre, patch.genre, 60),
        (&mut sample.kind, patch.kind, 20),
    ] {
        if let Some(value) = value {
            validate_text(&value, max)?;
            *target = value.trim().into();
        }
    }
    ensure!(
        ["Loop", "One-shot"].contains(&sample.kind.as_str()),
        "Sample type must be Loop or One-shot"
    );
    if let Some(bpm) = patch.bpm {
        ensure!(
            bpm.is_finite() && (20.0..=400.0).contains(&bpm),
            "BPM must be 20–400"
        );
        sample.bpm = Some(bpm);
    }
    if let Some(key) = patch.key {
        ensure!(key.len() <= 30, "Key is too long");
        sample.key = if key.is_empty() { None } else { Some(key) };
    }
    if let Some(tags) = patch.tags {
        ensure!(tags.len() <= 24, "Use at most 24 tags");
        for tag in &tags {
            validate_text(tag, 48)?;
        }
        sample.tags = tags;
    }
    Ok(())
}
pub fn infer_instrument(name: &str) -> &'static str {
    match crate::taxonomy::classify(name).instrument.value.as_deref() {
        Some("Drums") => "Drums",
        Some("Bass") => "Bass",
        Some("Keys") => "Keys",
        Some("Guitar") => "Guitar",
        Some("Vocals") => "Vocals",
        Some("Percussion") => "Percussion",
        Some("Synth") => "Synth",
        Some("FX") => "FX",
        _ => "Other",
    }
}
/// Filename declarations win over estimates; ambiguous take/pack numbers do not.
pub fn bpm_from_name(name: &str) -> Option<f64> {
    let path = Path::new(name);
    let stem = if audio::validate_audio_extension(path).is_ok() {
        path.file_stem()?
    } else {
        path.file_name()?
    }
    .to_str()?
    .to_ascii_lowercase();
    let tokens: Vec<_> = stem
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter(|s| !s.is_empty())
        .collect();
    for (i, token) in tokens.iter().enumerate() {
        let explicit = if *token == "bpm" {
            tokens.get(i + 1).copied()
        } else {
            token
                .strip_suffix("bpm")
                .or_else(|| token.strip_prefix("bpm"))
        };
        if let Some(value) = explicit
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| (30.0..=300.0).contains(v))
        {
            return Some(value);
        }
    }
    let mut values = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let previous = i
            .checked_sub(1)
            .and_then(|p| tokens.get(p))
            .copied()
            .unwrap_or("");
        let next = tokens.get(i + 1).copied().unwrap_or("");
        if [
            "take", "part", "vol", "volume", "pack", "version", "v", "sample", "track",
        ]
        .contains(&previous)
            || ["hz", "khz", "bit", "bits"].contains(&next)
        {
            continue;
        }
        if let Ok(value) = token.parse::<f64>() {
            if (55.0..=210.0).contains(&value) {
                values.push(value)
            }
        }
    }
    values.dedup();
    if values.len() == 1 {
        Some(values[0])
    } else {
        None
    }
}
pub fn key_from_name(name: &str) -> Option<String> {
    let stem = Path::new(name)
        .file_stem()?
        .to_str()?
        .replace('♯', "#")
        .replace('♭', "b");
    let tokens: Vec<_> = stem
        .split(|c: char| c.is_whitespace() || ['_', '-', '(', ')', '[', ']', '.'].contains(&c))
        .filter(|s| !s.is_empty())
        .collect();
    for (i, token) in tokens.iter().enumerate() {
        let lower = token.to_ascii_lowercase();
        for (note, canonical) in [
            ("c#", "C#"),
            ("db", "C#"),
            ("d#", "D#"),
            ("eb", "D#"),
            ("f#", "F#"),
            ("gb", "F#"),
            ("g#", "G#"),
            ("ab", "G#"),
            ("a#", "A#"),
            ("bb", "A#"),
            ("c", "C"),
            ("d", "D"),
            ("e", "E"),
            ("f", "F"),
            ("g", "G"),
            ("a", "A"),
            ("b", "B"),
        ] {
            if let Some(tail) = lower.strip_prefix(note) {
                let next = tokens
                    .get(i + 1)
                    .copied()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let tail = if tail.is_empty() { next.as_str() } else { tail };
                let mode = match tail {
                    "min" | "minor" | "m" => "minor",
                    "maj" | "major" => "major",
                    _ => continue,
                };
                return Some(format!("{canonical} {mode}"));
            }
        }
    }
    None
}
pub fn key_semitones(from: Option<&str>, to: Option<&str>) -> i32 {
    let pc = |s: &str| -> Option<i32> {
        Some(match s.split_whitespace().next()? {
            "C" => 0,
            "C#" | "Db" => 1,
            "D" => 2,
            "D#" | "Eb" => 3,
            "E" => 4,
            "F" => 5,
            "F#" | "Gb" => 6,
            "G" => 7,
            "G#" | "Ab" => 8,
            "A" => 9,
            "A#" | "Bb" => 10,
            "B" => 11,
            _ => return None,
        })
    };
    match (from.and_then(pc), to.and_then(pc)) {
        (Some(a), Some(b)) => (b - a + 6).rem_euclid(12) - 6,
        _ => 0,
    }
}
pub fn color_for(hash: &str) -> String {
    ["mint", "amber", "violet", "rose", "blue", "cyan"]
        [hash.bytes().map(|b| b as usize).sum::<usize>() % 6]
        .into()
}

impl Library {
    pub fn trim_cache(&self, keep: Option<&Path>) -> Result<u64> {
        let limit = self.settings()?.cache_limit_gb as u64 * 1024 * 1024 * 1024;
        let mut files = Vec::new();
        let mut total = 0u64;
        let mut removed = 0u64;
        for entry in fs::read_dir(self.cache_dir())? {
            let path = entry?.path();
            let metadata = fs::symlink_metadata(&path)?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                continue;
            }
            let size = metadata.len();
            total += size;
            if keep != Some(path.as_path())
                && path.extension().and_then(|v| v.to_str()) != Some("part")
            {
                files.push((metadata.modified().unwrap_or(UNIX_EPOCH), path, size));
            }
        }
        files.sort_by_key(|f| f.0);
        for (_, path, size) in files {
            if total <= limit {
                break;
            }
            fs::remove_file(path)?;
            total = total.saturating_sub(size);
            removed += size;
        }
        Ok(removed)
    }
}

/// Alias names must not collide with samples.id (SQLite resolves GROUP BY to the source column).
/// The most rows one search returns; the UI pages with the same number.
pub const MAX_PAGE: u32 = 500;
pub const PACK_LIST_SQL: &str = "SELECT COALESCE(NULLIF(json_extract(payload,'$.packId'),''),json_extract(payload,'$.pack')) AS pack_identity,MAX(COALESCE(NULLIF(json_extract(payload,'$.packSeriesName'),''),json_extract(payload,'$.pack'))) AS pack_name,json_extract(payload,'$.color') AS color,count(*) AS n,json_extract(payload,'$.genre') AS genre,MAX(json_extract(payload,'$.coverAssetId')) AS cover FROM samples WHERE COALESCE(json_extract(payload,'$.ownerHidden'),0)=0 AND NOT(json_extract(payload,'$.cloudState')='removed' AND vault_path IS NULL) AND (?1 OR json_extract(payload,'$.source')!='demo') GROUP BY pack_identity ORDER BY max(json_extract(payload,'$.createdAt')) DESC LIMIT 1000";

#[cfg(test)]
mod pack_list_index_tests {
    #[test]
    fn the_pack_list_reads_only_its_index() {
        let t = tempfile::tempdir().unwrap();
        let library = super::Library::open(super::LibraryConfig {
            data_dir: t.path().join("data"),
            music_dir: t.path().join("music"),
            min_free_bytes: 0,
        })
        .unwrap();
        let db = library.connect().unwrap();
        let plan: Vec<String> = db
            .prepare(&format!("EXPLAIN QUERY PLAN {}", super::PACK_LIST_SQL)).unwrap()
            .query_map([true], |r| r.get::<_, String>(3)).unwrap()
            .collect::<rusqlite::Result<_>>().unwrap();
        assert!(plan.iter().any(|p| p.contains("USING INDEX sample_pack_list_idx")), "{plan:?}");
    }
}

const GB: u64 = 1024 * 1024 * 1024;
/// Set once settings were saved with the new free-space default in place.
const RESERVE_CHOSEN: &str = "min_free_gb_v2";
/// Free space always left for the app's own small files.
const APP_DATA_RESERVE: u64 = GB;

/// `bytes` fit with `reserve` left over, or an error with the numbers. The
/// app shows this text translated (see errorMessage in src/lib/api.ts), so
/// keep its shape: "Not enough disk space: X GB free, Y GB needed".
fn enough_space(free: u64, bytes: u64, reserve: u64) -> Result<()> {
    if free.saturating_sub(bytes) >= reserve {
        return Ok(());
    }
    let gb = |n: u64| format!("{:.1} GB", n as f64 / GB as f64);
    anyhow::bail!(
        "Not enough disk space: {} free, {} needed (the download plus {} kept free). Free up space or choose another folder.",
        gb(free),
        gb(bytes.saturating_add(reserve)),
        gb(reserve)
    )
}

#[cfg(test)]
mod space_tests {
    use super::*;

    #[test]
    fn small_files_fit_where_the_library_reserve_would_not() {
        let free = 7 * GB;
        assert!(enough_space(free, 300 * 1024 * 1024, 10 * GB).is_err());
        assert!(enough_space(free, 300 * 1024 * 1024, APP_DATA_RESERVE).is_ok());
        let message = enough_space(free, GB, 10 * GB).unwrap_err().to_string();
        assert!(message.starts_with("Not enough disk space: 7.0 GB free, 11.0 GB needed"), "{message}");
    }
}
