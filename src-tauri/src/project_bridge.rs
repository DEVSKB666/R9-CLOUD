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

/// Project archives extract here, one folder per project id, so a second
/// "open in FL" reuses the files instead of downloading again.
fn project_cache_root() -> PathBuf {
    std::env::temp_dir().join("r9-cloud-projects")
}

/// Walk an extracted project dir and collect every `.flp`, bounded in depth.
fn collect_flp(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 16 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(ft) if ft.is_dir() => collect_flp(&path, depth + 1, out),
            Ok(_) if path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("flp")) => {
                out.push(path);
            }
            _ => {}
        }
    }
}

/// The project's main `.flp` — the shallowest, then shortest-named one.
fn find_flp(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    let mut found = Vec::new();
    collect_flp(dir, 0, &mut found);
    found.into_iter().min_by_key(|p| (p.components().count(), p.as_os_str().len()))
}

/// Extract the archive into `dest` (replacing any previous copy), guarding
/// against zip-slip, and return the project's main `.flp`.
fn extract_and_find_flp(zip_path: &Path, dest: &Path) -> anyhow::Result<PathBuf> {
    if dest.exists() {
        let _ = std::fs::remove_dir_all(dest);
    }
    std::fs::create_dir_all(dest)?;
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        // enclosed_name() drops any `..` / absolute path; re-check the join stays under dest.
        let rel = match entry.enclosed_name() {
            Some(name) => PathBuf::from(name),
            None => continue,
        };
        let out = dest.join(&rel);
        if !out.starts_with(dest) {
            continue;
        }
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut writer = std::fs::File::create(&out)?;
            std::io::copy(&mut entry, &mut writer)?;
        }
    }
    find_flp(dest).ok_or_else(|| anyhow::anyhow!("ไม่พบไฟล์ .flp ในโปรเจกต์นี้"))
}

/// Download a project's ZIP from the cloud, extract it to a local cache, and
/// return the path of its `.flp` ready for [`open_project_in_fl`].
#[tauri::command]
pub async fn prepare_project(state: tauri::State<'_, crate::State>, project_id: String) -> Response<String> {
    project_id_ok(&project_id)?;
    let dir = project_cache_root().join(&project_id);
    // Already extracted from an earlier open — reuse it.
    if let Some(flp) = find_flp(&dir) {
        return Ok(flp.to_string_lossy().into_owned());
    }

    let zip_path = project_cache_root().join(format!("{project_id}.zip"));
    // Matches the server's 64 GiB extract ceiling.
    const MAX_BYTES: u64 = 64 * 1024 * 1024 * 1024;
    crate::remote::download_to_file(&state, &format!("/v1/projects/{project_id}/archive"), &zip_path, MAX_BYTES)
        .await
        .map_err(crate::err)?;

    let source = zip_path.clone();
    let target = dir.clone();
    let flp = crate::blocking(move || extract_and_find_flp(&source, &target)).await?;
    let _ = std::fs::remove_file(&zip_path);
    Ok(flp.to_string_lossy().into_owned())
}

fn project_id_ok(project_id: &str) -> Result<(), String> {
    if project_id.is_empty() || project_id.len() > 64 || !project_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("โปรเจกต์ไม่ถูกต้อง".into());
    }
    Ok(())
}

/// Bytes under `dir`, not following links, bounded in depth.
fn dir_size(dir: &Path, depth: usize) -> u64 {
    if depth > 16 {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => dir_size(&entry.path(), depth + 1),
            Ok(meta) if meta.is_file() => meta.len(),
            _ => 0,
        })
        .sum()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectLocal {
    /// FL Studio is installed on this computer.
    pub fl_installed: bool,
    /// The project is already downloaded and extracted (opens offline).
    pub cached: bool,
    pub cache_bytes: u64,
}

/// What this computer has for a project: FL Studio, and a local copy.
#[tauri::command]
pub async fn project_local_info(app: tauri::AppHandle, project_id: String) -> Response<ProjectLocal> {
    project_id_ok(&project_id)?;
    crate::blocking(move || {
        let dir = project_cache_root().join(&project_id);
        let cached = find_flp(&dir).is_some();
        Ok(ProjectLocal {
            fl_installed: crate::chords::fl_studio_path(&app).is_some(),
            cached,
            cache_bytes: if cached { dir_size(&dir, 0) } else { 0 },
        })
    })
    .await
}

/// Save a project's ZIP where the user picks. Returns the saved path, or
/// `None` when the dialog was cancelled.
#[tauri::command]
pub async fn export_project_zip(
    state: tauri::State<'_, crate::State>,
    project_id: String,
    file_name: String,
) -> Response<Option<String>> {
    project_id_ok(&project_id)?;
    let safe: String = file_name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c })
        .collect();
    let safe = safe.trim();
    let name = if safe.is_empty() { format!("{project_id}.zip") } else { format!("{safe}.zip") };
    let Some(target) = rfd::AsyncFileDialog::new().set_title("Download project ZIP").set_file_name(&name).save_file().await else {
        return Ok(None);
    };
    let destination = target.path().to_path_buf();
    // Same ceiling as opening a project.
    const MAX_BYTES: u64 = 64 * 1024 * 1024 * 1024;
    crate::remote::download_to_file(&state, &format!("/v1/projects/{project_id}/archive"), &destination, MAX_BYTES)
        .await
        .map_err(crate::err)?;
    Ok(Some(destination.to_string_lossy().into_owned()))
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
