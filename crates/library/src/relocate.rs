//! Moving a folder the library points into. The product was renamed from
//! SampleVault to R9 CLOUD; its folders moved with it, and every stored path
//! under the old folder has to follow.

use crate::library::Library;
use anyhow::Result;
use std::path::Path;

/// The folder made inside the folder a user picks for DAW files.
pub const VAULT_FOLDER: &str = "R9 CLOUD Library";
pub const LEGACY_VAULT_FOLDER: &str = "SampleVault Library";

/// Columns that hold absolute file or folder paths.
const PATH_COLUMNS: [(&str, &str); 6] = [
    ("samples", "source_path"),
    ("samples", "vault_path"),
    ("roots", "path"),
    ("storage_roots", "path"),
    ("prepared", "path"),
    ("daw_originals", "path"),
];

/// `old` itself, or a path inside it, with `old` replaced by `new`.
pub fn moved(path: &str, old: &str, new: &str) -> Option<String> {
    if path == old {
        return Some(new.to_owned());
    }
    let rest = path.strip_prefix(old)?;
    (rest.starts_with('/') || rest.starts_with('\\')).then(|| format!("{new}{rest}"))
}

impl Library {
    /// Renames a DAW folder made before the rename ("SampleVault Library") to
    /// "R9 CLOUD Library" beside it and points the library at it. Nothing
    /// changes when the folder is elsewhere, the new name is taken, or the
    /// rename fails (files open in a DAW on Windows): the old folder keeps working.
    pub fn adopt_vault_name(&self) -> Result<bool> {
        let Ok(root) = self.vault_root() else { return Ok(false) };
        if root.file_name().and_then(|n| n.to_str()) != Some(LEGACY_VAULT_FOLDER) {
            return Ok(false);
        }
        let next = root.with_file_name(VAULT_FOLDER);
        if next.exists() || !root.is_dir() || std::fs::rename(&root, &next).is_err() {
            return Ok(false);
        }
        if let Err(error) = self.relocate(&root, &next) {
            // Put the folder back so stored paths stay true.
            let _ = std::fs::rename(&next, &root);
            return Err(error);
        }
        Ok(true)
    }

    /// Points every stored path under `old` at `new` instead, in one
    /// transaction. Returns how many values changed.
    pub fn relocate(&self, old: &Path, new: &Path) -> Result<usize> {
        let (old, new) = (old.to_string_lossy().into_owned(), new.to_string_lossy().into_owned());
        if old == new || old.is_empty() {
            return Ok(0);
        }
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut changed = 0;
        for (table, column) in PATH_COLUMNS {
            let rows: Vec<String> = {
                let mut stmt = tx.prepare(&format!("SELECT {column} FROM {table} WHERE {column} IS NOT NULL AND substr({column},1,length(?1))=?1"))?;
                let rows = stmt.query_map([&old], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                rows
            };
            for path in rows {
                if let Some(next) = moved(&path, &old, &new) {
                    // A unique path can already exist under the new name (the
                    // library registers the new DAW folder as soon as it opens).
                    // That row stands for the same folder: keep it and drop the
                    // old one where the row is only the path, otherwise leave
                    // the old row. One taken path used to roll back the whole
                    // move, leaving the library pointed at a folder that no
                    // longer exists.
                    let updated = tx.execute(&format!("UPDATE OR IGNORE {table} SET {column}=?1 WHERE {column}=?2"), [&next, &path])?;
                    if updated == 0 && table == "storage_roots" {
                        tx.execute("DELETE FROM storage_roots WHERE path=?1", [&path])?;
                    }
                    changed += updated;
                }
            }
        }
        // Settings store paths inside values (vault_root, app_settings JSON).
        let values: Vec<(String, String)> = {
            let mut stmt = tx.prepare("SELECT key,value FROM settings")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        for (key, value) in values {
            let next = if let Some(direct) = moved(&value, &old, &new) {
                direct
            } else if let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&value) {
                if !relocate_json(&mut json, &old, &new) {
                    continue;
                }
                json.to_string()
            } else {
                continue;
            };
            changed += tx.execute("UPDATE settings SET value=?1 WHERE key=?2", [&next, &key])?;
        }
        tx.commit()?;
        Ok(changed)
    }
}

fn relocate_json(value: &mut serde_json::Value, old: &str, new: &str) -> bool {
    match value {
        serde_json::Value::String(s) => match moved(s, old, new) {
            Some(next) => {
                *s = next;
                true
            }
            None => false,
        },
        serde_json::Value::Array(items) => items.iter_mut().fold(false, |any, v| relocate_json(v, old, new) | any),
        serde_json::Value::Object(map) => map.values_mut().fold(false, |any, v| relocate_json(v, old, new) | any),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::LibraryConfig;

    #[test]
    fn only_paths_inside_the_folder_move() {
        assert_eq!(moved("/m/SampleVault/a.wav", "/m/SampleVault", "/m/R9 CLOUD").as_deref(), Some("/m/R9 CLOUD/a.wav"));
        assert_eq!(moved("/m/SampleVault", "/m/SampleVault", "/m/R9 CLOUD").as_deref(), Some("/m/R9 CLOUD"));
        assert_eq!(moved("C:\\Music\\SampleVault\\a.wav", "C:\\Music\\SampleVault", "C:\\Music\\R9 CLOUD").as_deref(), Some("C:\\Music\\R9 CLOUD\\a.wav"));
        assert_eq!(moved("/m/SampleVault Extra/a.wav", "/m/SampleVault", "/m/R9 CLOUD"), None, "a sibling with a longer name stays");
    }

    #[test]
    fn a_path_already_registered_under_the_new_name_does_not_stop_the_move() {
        let t = tempfile::tempdir().unwrap();
        let library = Library::open(LibraryConfig { data_dir: t.path().join("data"), music_dir: t.path().join("music"), min_free_bytes: 0 }).unwrap();
        let music = t.path().join("music").canonicalize().unwrap();
        let (old, new) = (music.join("SampleVault"), music.join("R9 CLOUD"));
        let db = library.connect().unwrap();
        for root in [&old, &new] {
            db.execute("INSERT OR IGNORE INTO storage_roots VALUES(?1)", [root.to_string_lossy().as_ref()]).unwrap();
        }
        library.set_value("vault_root", &old.join("Library").to_string_lossy()).unwrap();
        library.relocate(&old, &new).unwrap();
        assert_eq!(library.vault_root().unwrap(), new.join("Library"));
        let roots: Vec<String> = db.prepare("SELECT path FROM storage_roots").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert!(!roots.contains(&old.to_string_lossy().into_owned()), "the old folder's row is gone");
        assert!(roots.contains(&new.to_string_lossy().into_owned()));
    }

    #[test]
    fn stored_paths_and_settings_follow_the_folder() {
        let t = tempfile::tempdir().unwrap();
        let library = Library::open(LibraryConfig { data_dir: t.path().join("data"), music_dir: t.path().join("music"), min_free_bytes: 0 }).unwrap();
        let old = t.path().join("music").canonicalize().unwrap().join("SampleVault Library");
        let new = t.path().join("music").canonicalize().unwrap().join("R9 CLOUD Library");
        let inside = old.join("Kick.wav").to_string_lossy().into_owned();
        library.connect().unwrap().execute("INSERT INTO storage_roots VALUES(?1)", [old.to_string_lossy().as_ref()]).unwrap();
        library.set_value("vault_root", &old.to_string_lossy()).unwrap();
        library.set_value("relocate_probe", &serde_json::json!({"vaultPath": inside, "other": "/elsewhere"}).to_string()).unwrap();
        let changed = library.relocate(&old, &new).unwrap();
        assert_eq!(changed, 3);
        assert_eq!(library.vault_root().unwrap(), new);
        let probe: serde_json::Value = serde_json::from_str(&library.get_value("relocate_probe").unwrap().unwrap()).unwrap();
        assert_eq!(probe["vaultPath"], new.join("Kick.wav").to_string_lossy().as_ref());
        assert_eq!(probe["other"], "/elsewhere");
        assert_eq!(library.relocate(&old, &new).unwrap(), 0, "running it again changes nothing");
    }

    #[test]
    fn a_daw_folder_from_before_the_rename_takes_the_new_name() {
        let t = tempfile::tempdir().unwrap();
        let library = Library::open(LibraryConfig { data_dir: t.path().join("data"), music_dir: t.path().join("music"), min_free_bytes: 0 }).unwrap();
        let picked = t.path().join("picked");
        std::fs::create_dir_all(picked.join(LEGACY_VAULT_FOLDER)).unwrap();
        std::fs::write(picked.join(LEGACY_VAULT_FOLDER).join("Kick.wav"), b"x").unwrap();
        let old = picked.canonicalize().unwrap().join(LEGACY_VAULT_FOLDER);
        library.set_value("vault_root", &old.to_string_lossy()).unwrap();
        assert!(library.adopt_vault_name().unwrap());
        let now = library.vault_root().unwrap();
        assert_eq!(now.file_name().unwrap(), VAULT_FOLDER);
        assert!(now.join("Kick.wav").is_file());
        assert!(!library.adopt_vault_name().unwrap(), "once is enough");
    }
}
