//! R9CLOUD Bridge (Phase 3): the desktop side of the Project Library.
//!
//! Two capabilities the cloud cannot provide on its own:
//!   * scanning the plugins installed on this computer, so a project's plugin
//!     dependencies can be shown as Installed or Missing;
//!   * opening a downloaded project's `.flp` in FL Studio.
//!
//! Scanning only reads well-known plugin directories and reports file names; it
//! never loads or runs a plugin.

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

type Response<T> = Result<T, String>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    /// Normalized key, e.g. "serum" or "massive-x".
    pub key: String,
    /// The plugin file's display name, e.g. "Serum".
    pub name: String,
    /// vst3 | vst | component (AU).
    pub format: String,
}

/// Fold a plugin or product name to the same key shape the cloud uses.
fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_matches('-').chars().take(48).collect()
}

/// The plugin directories to scan for this platform: (absolute path, format).
fn plugin_dirs() -> Vec<(PathBuf, &'static str)> {
    let mut dirs: Vec<(PathBuf, &'static str)> = Vec::new();
    if cfg!(target_os = "macos") {
        let home = std::env::var("HOME").unwrap_or_default();
        for base in ["/Library/Audio/Plug-Ins", &format!("{home}/Library/Audio/Plug-Ins")] {
            dirs.push((Path::new(base).join("VST3"), "vst3"));
            dirs.push((Path::new(base).join("VST"), "vst"));
            dirs.push((Path::new(base).join("Components"), "component"));
        }
    } else if cfg!(target_os = "windows") {
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
        let common = std::env::var("CommonProgramFiles").unwrap_or_else(|_| format!("{pf}\\Common Files"));
        dirs.push((Path::new(&common).join("VST3"), "vst3"));
        dirs.push((PathBuf::from(format!("{pf}\\VSTPlugins")), "vst"));
        dirs.push((PathBuf::from(format!("{pf}\\Steinberg\\VstPlugins")), "vst"));
        dirs.push((PathBuf::from(format!("{pf}\\Common Files\\VST3")), "vst3"));
    }
    dirs
}

/// `#[tauri::command]` wrapper around [`scan`].
#[tauri::command]
pub fn scan_plugins() -> Response<Vec<InstalledPlugin>> {
    Ok(scan(&plugin_dirs()))
}

/// Read the plugin file names out of the given directories (one level deep).
fn scan(dirs: &[(PathBuf, &'static str)]) -> Vec<InstalledPlugin> {
    // Keep the best format per key (vst3 > vst > component) and dedupe.
    let rank = |f: &str| match f {
        "vst3" => 3,
        "vst" => 2,
        _ => 1,
    };
    let mut found: BTreeMap<String, InstalledPlugin> = BTreeMap::new();
    for (dir, format) in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            // A plugin is a bundle/file named like "Serum.vst3".
            if !matches!(ext.as_str(), "vst3" | "vst" | "dll" | "component") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let name = stem.trim();
            let key = slug(name);
            if key.is_empty() {
                continue;
            }
            match found.get(&key) {
                Some(existing) if rank(&existing.format) >= rank(format) => {}
                _ => {
                    found.insert(key.clone(), InstalledPlugin { key, name: name.to_string(), format: (*format).to_string() });
                }
            }
        }
    }
    found.into_values().collect()
}

/// Whether a required plugin (its cloud key and display name) is satisfied by
/// the set of installed plugin keys. Pure, so it can be unit tested.
pub fn is_installed(installed_keys: &std::collections::HashSet<String>, required_key: &str, display_name: &str) -> bool {
    if installed_keys.contains(required_key) {
        return true;
    }
    let display = slug(display_name);
    !display.is_empty()
        && installed_keys
            .iter()
            .any(|k| k == &display || k.contains(&display) || display.contains(k.as_str()))
}

/// Open a downloaded project's `.flp` in FL Studio.
#[tauri::command]
pub fn open_project_in_fl(app: tauri::AppHandle, path: String) -> Response<()> {
    let flp = PathBuf::from(&path);
    if !flp.is_file() || flp.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("flp")) != Some(true) {
        return Err("ไม่พบไฟล์ .flp".into());
    }
    #[cfg(target_os = "macos")]
    if let Some(fl) = crate::chords::fl_studio_path(&app) {
        let status = std::process::Command::new("/usr/bin/open").arg("-a").arg(&fl).arg(&flp).status().map_err(crate::err)?;
        if status.success() {
            return Ok(());
        }
    }
    let _ = &app;
    // Fall back to the file's default association (FL registers .flp).
    open::that(&flp).map_err(crate::err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn matches_by_key_name_and_substring() {
        let installed: HashSet<String> = ["serum", "massive-x", "fabfilter-pro-q-3"].into_iter().map(String::from).collect();
        assert!(is_installed(&installed, "serum", "Serum"));
        assert!(is_installed(&installed, "massive-x", "Massive X"));
        // Display name resolves even when the stored key differs.
        assert!(is_installed(&installed, "unknown-key", "FabFilter Pro-Q 3"));
        assert!(!is_installed(&installed, "sylenth1", "Sylenth1"));
    }

    #[test]
    fn scan_reads_plugin_file_names() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("r9-scan-{unique}"));
        std::fs::create_dir_all(dir.join("VST3")).unwrap();
        std::fs::write(dir.join("VST3").join("Serum.vst3"), b"x").unwrap();
        std::fs::write(dir.join("VST3").join("notes.txt"), b"x").unwrap();
        let found = scan(&[(dir.join("VST3"), "vst3")]);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].key, "serum");
        assert_eq!(found[0].format, "vst3");
    }
}
