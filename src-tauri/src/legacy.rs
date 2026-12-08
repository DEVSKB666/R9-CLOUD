//! Carrying an installation over from SampleVault to R9 CLOUD.
//!
//! The rename changed the bundle identifier (and with it the app data folder)
//! and the default DAW folder in ~/Music. On the first launch after the
//! update the old folders are moved to the new names so the library, the
//! downloaded AI models and the DAW files stay where the app looks for them.
//! A move that cannot finish leaves everything where it was and the app keeps
//! using the old folder: nothing is deleted.

use std::path::{Path, PathBuf};

pub const OLD_IDENTIFIER: &str = "studio.samplevault.desktop";
pub const OLD_MUSIC: &str = "SampleVault";
pub const NEW_MUSIC: &str = "R9 CLOUD";
const MARKER: &str = "migrated-from.txt";

/// A folder that moved: stored paths under `from` must now point under `to`.
#[derive(Debug, Clone, PartialEq)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// The app data folder to use. Moves the old identifier's folder into `new`
/// when `new` has no library yet; on failure returns the old folder.
pub fn adopt_data_dir(new: &Path) -> (PathBuf, Option<Moved>) {
    let Some(old) = new.parent().map(|p| p.join(OLD_IDENTIFIER)) else {
        return (new.into(), None);
    };
    if old == new || !old.join("library.sqlite").is_file() || new.join("library.sqlite").exists() {
        return (new.into(), None);
    }
    let Ok(from) = old.canonicalize() else {
        return (new.into(), None);
    };
    match move_entries(&old, new) {
        Ok(()) => {
            let _ = std::fs::write(new.join(MARKER), from.to_string_lossy().as_bytes());
            let _ = std::fs::remove_dir(&old);
            let to = new.canonicalize().unwrap_or_else(|_| new.into());
            (new.into(), Some(Moved { from, to }))
        }
        Err(error) => {
            tracing::warn!(%error, "Keeping the SampleVault data folder: it could not be moved");
            (old, None)
        }
    }
}

/// The DAW folder to use in `music_parent` (~/Music). Renames
/// ~/Music/SampleVault to ~/Music/R9 CLOUD when only the old one exists.
pub fn adopt_music_dir(music_parent: &Path) -> (PathBuf, Option<Moved>) {
    let (old, new) = (music_parent.join(OLD_MUSIC), music_parent.join(NEW_MUSIC));
    if new.exists() || !old.is_dir() {
        return (new, None);
    }
    let Ok(from) = old.canonicalize() else {
        return (new, None);
    };
    match std::fs::rename(&old, &new) {
        Ok(()) => {
            let to = new.canonicalize().unwrap_or_else(|_| new.clone());
            (new, Some(Moved { from, to }))
        }
        Err(error) => {
            tracing::warn!(%error, "Keeping ~/Music/SampleVault: it could not be renamed");
            (old, None)
        }
    }
}

/// The old ~/Music/SampleVault folder when the library still points into it
/// although it was renamed to ~/Music/R9 CLOUD (an earlier move that could
/// not update the stored paths). Returns (old, new) to relocate.
pub fn stale_music_dir(music_parent: &Path, vault_root: &Path) -> Option<(PathBuf, PathBuf)> {
    let (old, new) = (music_parent.join(OLD_MUSIC), music_parent.join(NEW_MUSIC));
    (vault_root.starts_with(&old) && !old.exists() && new.is_dir()).then_some((old, new))
}

/// Caches and preferences the SampleVault app left under its old names
/// (relative to the home folder). Their content moved or was rebuilt under
/// R9 CLOUD's names; only these exact paths are removed.
const OLD_LEFTOVERS: &[&str] = &[
    "Library/WebKit/studio.samplevault.desktop",
    "Library/WebKit/samplevault",
    "Library/Caches/studio.samplevault.desktop",
    "Library/Caches/samplevault",
    "Library/HTTPStorages/studio.samplevault.desktop",
    "Library/Saved Application State/studio.samplevault.desktop.savedState",
    "Library/Preferences/studio.samplevault.desktop.plist",
    "Library/Preferences/samplevault.plist",
    "AppData/Local/studio.samplevault.desktop",
];

/// Removes what the SampleVault app left under its old names, once its data
/// has moved to R9 CLOUD (`data` holds the move marker) and the old app is no
/// longer installed. "SampleVault Setup" is removed only when empty.
pub fn retire_old_leftovers(home: &Path, data: &Path) -> usize {
    if !data.join(MARKER).is_file() || Path::new("/Applications/SampleVault.app").exists() || home.join("Applications/SampleVault.app").exists() {
        return 0;
    }
    let mut removed = 0;
    for relative in OLD_LEFTOVERS {
        let path = home.join(relative);
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        let result = if meta.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        match result {
            Ok(()) => removed += 1,
            Err(error) => tracing::debug!(%error, path = %path.display(), "An old SampleVault leftover stays for now"),
        }
    }
    if std::fs::remove_dir(home.join("Library/Application Support/SampleVault Setup")).is_ok() {
        removed += 1;
    }
    removed
}

/// Moves every entry of `old` into `new`. All or nothing: entries already moved
/// go back when one fails. Entries `new` already has (a fresh WebView cache)
/// are left in `old`.
fn move_entries(old: &Path, new: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(new)?;
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(old)? {
        let entry = entry?;
        let target = new.join(entry.file_name());
        if target.exists() {
            continue;
        }
        if let Err(error) = std::fs::rename(entry.path(), &target) {
            for (from, to) in done.into_iter().rev() {
                let _ = std::fs::rename(to, from);
            }
            return Err(error);
        }
        done.push((entry.path(), target));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_data_folder_moves_into_the_new_one() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join(OLD_IDENTIFIER);
        let new = t.path().join("com.r9clubradio.r9cloud");
        std::fs::create_dir_all(old.join("optional-features/stems")).unwrap();
        std::fs::write(old.join("library.sqlite"), b"db").unwrap();
        std::fs::write(old.join("optional-features/stems/model.pt"), b"m").unwrap();
        // The new WebView may already have made its own folder.
        std::fs::create_dir_all(new.join("EBWebView")).unwrap();
        let (dir, moved) = adopt_data_dir(&new);
        assert_eq!(dir, new);
        let moved = moved.unwrap();
        assert!(moved.from.ends_with(OLD_IDENTIFIER));
        assert_eq!(std::fs::read(new.join("library.sqlite")).unwrap(), b"db");
        assert!(new.join("optional-features/stems/model.pt").is_file(), "AI models come along");
        assert!(!old.exists(), "the emptied old folder is removed");
        assert!(adopt_data_dir(&new).1.is_none(), "a second launch does nothing");
    }

    #[test]
    fn a_library_left_pointing_at_the_old_music_folder_is_found() {
        let t = tempfile::tempdir().unwrap();
        let music = t.path();
        std::fs::create_dir_all(music.join(NEW_MUSIC).join("Library")).unwrap();
        let stale = music.join(OLD_MUSIC).join("Library");
        assert_eq!(stale_music_dir(music, &stale), Some((music.join(OLD_MUSIC), music.join(NEW_MUSIC))));
        assert_eq!(stale_music_dir(music, &music.join(NEW_MUSIC).join("Library")), None);
        std::fs::create_dir_all(music.join(OLD_MUSIC)).unwrap();
        assert_eq!(stale_music_dir(music, &stale), None, "both exist: nothing is guessed");
    }

    #[test]
    fn old_leftovers_go_only_after_the_move() {
        let t = tempfile::tempdir().unwrap();
        let (home, data) = (t.path().join("home"), t.path().join("data"));
        let webkit = home.join("Library/WebKit/studio.samplevault.desktop");
        std::fs::create_dir_all(&webkit).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(home.join("Library/Preferences")).unwrap();
        std::fs::write(home.join("Library/Preferences/samplevault.plist"), b"p").unwrap();
        std::fs::write(home.join("Library/Preferences/other.plist"), b"keep").unwrap();
        assert_eq!(retire_old_leftovers(&home, &data), 0, "nothing goes before the data moved");
        assert!(webkit.is_dir());
        std::fs::write(data.join(MARKER), b"/old").unwrap();
        assert_eq!(retire_old_leftovers(&home, &data), 2);
        assert!(!webkit.exists());
        assert!(!home.join("Library/Preferences/samplevault.plist").exists());
        assert!(home.join("Library/Preferences/other.plist").is_file(), "only the listed paths go");
    }

    #[test]
    fn a_new_library_is_never_overwritten() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join(OLD_IDENTIFIER);
        let new = t.path().join("com.r9clubradio.r9cloud");
        for dir in [&old, &new] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(old.join("library.sqlite"), b"old").unwrap();
        std::fs::write(new.join("library.sqlite"), b"new").unwrap();
        assert_eq!(adopt_data_dir(&new), (new.clone(), None));
        assert_eq!(std::fs::read(new.join("library.sqlite")).unwrap(), b"new");
        assert!(old.join("library.sqlite").is_file());
    }

    #[test]
    fn a_fresh_install_starts_in_the_new_folder() {
        let t = tempfile::tempdir().unwrap();
        let new = t.path().join("com.r9clubradio.r9cloud");
        assert_eq!(adopt_data_dir(&new), (new, None));
        assert_eq!(adopt_music_dir(t.path()), (t.path().join(NEW_MUSIC), None));
    }

    #[test]
    fn the_music_folder_takes_the_new_name() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join(OLD_MUSIC).join("Library")).unwrap();
        std::fs::write(t.path().join(OLD_MUSIC).join("Library/Kick.wav"), b"k").unwrap();
        let (dir, moved) = adopt_music_dir(t.path());
        assert_eq!(dir, t.path().join(NEW_MUSIC));
        assert!(moved.is_some());
        assert!(dir.join("Library/Kick.wav").is_file());
        // Both exist (the user made one): nothing moves.
        std::fs::create_dir_all(t.path().join(OLD_MUSIC)).unwrap();
        assert_eq!(adopt_music_dir(t.path()), (t.path().join(NEW_MUSIC), None));
    }

    #[test]
    fn a_failed_move_puts_back_what_it_moved() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("old");
        let new = t.path().join("new");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("a"), b"a").unwrap();
        std::fs::write(old.join("b"), b"b").unwrap();
        // `new` is a file, so nothing can be created in it.
        std::fs::write(&new, b"x").unwrap();
        assert!(move_entries(&old, &new).is_err());
        assert!(old.join("a").is_file() && old.join("b").is_file());
    }
}
