//! Where FL Studio lives on this computer: the app itself (to find its MIDI
//! script folders) and its user settings. The chords are made inside FL Studio
//! by the Link scripts (see fl_link.rs); this module only finds folders.

use std::path::{Path, PathBuf};
use tauri::Manager;

/// The piano roll script earlier versions installed (a dialog in Tools > Scripts).
/// The one-key Link replaces it, so it is removed when found.
const OLD_FL_SCRIPT_NAME: &str = "R9 Bass to Chords.pyscript";

/// Where an app is installed. A path component may contain one `*`.
struct KnownDaw {
    /// Relative to /Applications and ~/Applications.
    mac: &'static [&'static str],
    /// Relative to a Windows root: `pf` = Program Files, `pd` = ProgramData.
    windows: &'static [(&'static str, &'static str)],
}

const FL_STUDIO: KnownDaw = KnownDaw {
    mac: &["FL Studio*.app"],
    windows: &[("pf", "Image-Line/FL Studio*/FL64.exe"), ("pf", "Image-Line/FL Studio*/FL.exe")],
};

/// Numbers compare as numbers ("Live 12" after "Live 9"), the rest as text.
fn natural_key(name: &str) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut digits = String::new();
    let mut text = String::new();
    for c in name.chars() {
        if c.is_ascii_digit() {
            if !text.is_empty() {
                out.push((0, std::mem::take(&mut text)));
            }
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push((digits.parse().unwrap_or(0), String::new()));
                digits.clear();
            }
            text.push(c.to_ascii_lowercase());
        }
    }
    if !digits.is_empty() {
        out.push((digits.parse().unwrap_or(0), String::new()));
    }
    if !text.is_empty() {
        out.push((0, text));
    }
    out
}

fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_ascii_lowercase(), name.to_ascii_lowercase());
    match pattern.split_once('*') {
        Some((prefix, suffix)) => name.len() >= prefix.len() + suffix.len() && name.starts_with(prefix) && name.ends_with(suffix),
        None => pattern == name,
    }
}

/// Expand a relative pattern ("Image-Line/FL Studio*/FL64.exe") under `base`,
/// newest version first.
fn expand(base: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut found = vec![base.to_path_buf()];
    for part in pattern.split('/') {
        let mut next = Vec::new();
        for dir in &found {
            if part.contains('*') {
                let Ok(entries) = std::fs::read_dir(dir) else { continue };
                let mut hits: Vec<PathBuf> = entries
                    .flatten()
                    .filter(|e| matches(part, &e.file_name().to_string_lossy()))
                    .map(|e| e.path())
                    .collect();
                hits.sort_by_key(|p| std::cmp::Reverse(natural_key(&p.file_name().unwrap_or_default().to_string_lossy())));
                next.extend(hits);
            } else {
                let candidate = dir.join(part);
                if candidate.exists() {
                    next.push(candidate);
                }
            }
        }
        found = next;
    }
    found
}

fn locate(daw: &KnownDaw, app: &tauri::AppHandle) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Ok(home) = app.path().home_dir() {
            roots.push(home.join("Applications"));
        }
        for root in &roots {
            for pattern in daw.mac {
                if let Some(hit) = expand(root, pattern).into_iter().find(|p| p.join("Contents").is_dir()) {
                    return Some(hit);
                }
            }
        }
        None
    } else if cfg!(target_os = "windows") {
        let env_dir = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let program_files = [env_dir("ProgramW6432"), env_dir("ProgramFiles"), env_dir("ProgramFiles(x86)")];
        let program_data = [env_dir("ProgramData")];
        for (root, pattern) in daw.windows {
            let roots: &[Option<PathBuf>] = if *root == "pd" { &program_data } else { &program_files };
            for base in roots.iter().flatten() {
                if let Some(hit) = expand(base, pattern).into_iter().find(|p| p.is_file()) {
                    return Some(hit);
                }
            }
        }
        None
    } else {
        None
    }
}

pub(crate) fn fl_studio_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    locate(&FL_STUDIO, app)
}

pub(crate) fn fl_scripts_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    // Documents may live elsewhere (e.g. OneDrive on Windows): ask the system.
    let documents = app.path().document_dir().ok()?;
    Some(documents.join("Image-Line").join("FL Studio").join("Settings").join("Piano roll scripts"))
}

/// Remove the dialog script earlier versions put in FL's piano roll menu.
pub fn remove_old_fl_script(app: &tauri::AppHandle) {
    let Some(dir) = fl_scripts_dir(app) else { return };
    for file in [dir.join(OLD_FL_SCRIPT_NAME), dir.join("R9").join(OLD_FL_SCRIPT_NAME)] {
        if file.is_file() {
            match std::fs::remove_file(&file) {
                Ok(()) => tracing::info!(path = %file.display(), "Removed the old R9 Bass to Chords script"),
                Err(error) => tracing::warn!(%error, "Could not remove the old FL Studio script"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_numbers_sort_naturally() {
        let mut names = vec!["Live 9", "Live 12", "Live 10"];
        names.sort_by_key(|n| std::cmp::Reverse(natural_key(n)));
        assert_eq!(names, ["Live 12", "Live 10", "Live 9"]);
    }

    #[test]
    fn wildcard_matching() {
        assert!(matches("FL Studio*.app", "FL Studio 2026.app"));
        assert!(matches("Ableton Live*.exe", "ableton live 12 suite.exe"));
        assert!(!matches("Cubase*.app", "Nuendo 13.app"));
        assert!(matches("GarageBand.app", "GarageBand.app"));
    }

    #[test]
    fn expands_versioned_folders_newest_first() {
        let root = std::env::temp_dir().join(format!("r9-daw-{}", std::process::id()));
        for version in ["FL Studio 21", "FL Studio 2026", "FL Studio 2024"] {
            std::fs::create_dir_all(root.join("Image-Line").join(version)).unwrap();
            std::fs::write(root.join("Image-Line").join(version).join("FL64.exe"), b"").unwrap();
        }
        let found = expand(&root, "Image-Line/FL Studio*/FL64.exe");
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(found.len(), 3);
        assert!(found[0].to_string_lossy().contains("FL Studio 2026"));
    }
}
