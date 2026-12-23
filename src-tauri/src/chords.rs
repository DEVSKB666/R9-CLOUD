//! Where FL Studio lives on this computer: the app itself (to find its MIDI
//! script folders) and its user settings. The chords are made inside FL Studio
//! by the Link scripts (see fl_link.rs); this module only finds folders and
//! FL Studio's own app icon for the page.

use crate::{err, Response, State};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use std::{
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
};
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

fn icon_cache(state: &State, app_path: &Path) -> PathBuf {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    app_path.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(app_path) {
        if let Ok(modified) = meta.modified() {
            modified.hash(&mut hasher);
        }
    }
    state.library.config.data_dir.join("daw-icons").join(format!("{:016x}.png", hasher.finish()))
}

/// The app's own icon file on macOS (from Info.plist, else any .icns).
#[cfg(target_os = "macos")]
fn mac_icns(app_path: &Path) -> Option<PathBuf> {
    let resources = app_path.join("Contents/Resources");
    let plist = app_path.join("Contents/Info.plist");
    let named = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", "Print :CFBundleIconFile"])
        .arg(&plist)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(name) = named {
        let file = if name.to_ascii_lowercase().ends_with(".icns") { name } else { format!("{name}.icns") };
        let candidate = resources.join(file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let mut icns: Vec<PathBuf> = std::fs::read_dir(&resources)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "icns"))
        .collect();
    icns.sort_by_key(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("appicon")));
    icns.into_iter().next()
}

/// Render the app's icon to a 128 px PNG with tools every system already has.
fn extract_icon(app_path: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out.parent().context("icon folder")?)?;
    #[cfg(target_os = "macos")]
    {
        let icns = mac_icns(app_path).context("No app icon")?;
        let status = Command::new("/usr/bin/sips")
            .args(["-s", "format", "png", "-Z", "128"])
            .arg(&icns)
            .arg("--out")
            .arg(out)
            .output()?;
        ensure!(status.status.success() && out.is_file(), "sips could not convert the icon");
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Paths travel in environment variables, never inside the script text.
        let script = "Add-Type -AssemblyName System.Drawing; \
            $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($env:R9_ICON_SOURCE); \
            $bitmap = $icon.ToBitmap(); \
            $bitmap.Save($env:R9_ICON_OUT, [System.Drawing.Imaging.ImageFormat]::Png)";
        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .env("R9_ICON_SOURCE", app_path)
            .env("R9_ICON_OUT", out)
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        ensure!(status.status.success() && out.is_file(), "Could not read the app icon");
        return Ok(());
    }
    #[allow(unreachable_code)]
    {
        let _ = (app_path, out);
        bail!("Icons are not supported on this system")
    }
}

fn icon_data_url(state: &State, app_path: &Path) -> Option<String> {
    let cached = icon_cache(state, app_path);
    if !cached.is_file() {
        if let Err(error) = extract_icon(app_path, &cached) {
            tracing::debug!(%error, path = %app_path.display(), "DAW icon unavailable");
            return None;
        }
    }
    let bytes = std::fs::read(&cached).ok()?;
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// FL Studio's own app icon as a PNG data URL (None: not installed or unreadable).
#[tauri::command]
pub async fn chords_fl_icon(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<Option<String>> {
    let state = state.inner().clone();
    crate::blocking(move || Ok(fl_studio_path(&app).and_then(|path| icon_data_url(&state, &path)))).await
}

/// The FL Studio the user pointed at themselves; it wins over searching.
const FL_CHOSEN_KEY: &str = "fl_studio_path";

/// FL64.exe / FL.exe, or "FL Studio ….app" on a Mac.
fn is_fl_studio(path: &std::path::Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    if cfg!(target_os = "macos") {
        name.starts_with("fl studio") && name.ends_with(".app") && path.is_dir()
    } else {
        ["fl64.exe", "fl.exe", "fl64 (scaled).exe", "fl (scaled).exe"].contains(&name.as_str()) && path.is_file()
    }
}

/// Lets the user show where FL Studio is. False = the dialog was closed.
#[tauri::command]
pub async fn fl_choose_path(state: tauri::State<'_, State>) -> Response<bool> {
    let dialog = rfd::AsyncFileDialog::new().set_title("FL64.exe");
    let dialog = if cfg!(target_os = "windows") { dialog.add_filter("FL Studio", &["exe"]) } else { dialog.set_directory("/Applications") };
    let Some(file) = dialog.pick_file().await else { return Ok(false) };
    if !is_fl_studio(file.path()) {
        return Err("Choose FL64.exe in the FL Studio folder.".into());
    }
    state.library.set_value(FL_CHOSEN_KEY, &file.path().to_string_lossy()).map_err(err)?;
    Ok(true)
}

pub(crate) fn fl_studio_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    // The page asks every few seconds: remember the answer while it stays true.
    static LAST: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
    let chosen = app.state::<State>().library.get_value(FL_CHOSEN_KEY).ok().flatten().map(PathBuf::from);
    if let Some(path) = chosen.filter(|path| is_fl_studio(path)) {
        return Some(path);
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref().is_some_and(|path| path.exists()) {
        return last.clone();
    }
    *last = find_fl_studio(app);
    last.clone()
}

fn find_fl_studio(app: &tauri::AppHandle) -> Option<PathBuf> {
    if let Some(path) = locate(&FL_STUDIO, app) {
        tracing::info!(?path, "FL Studio exe located (Program Files glob)");
        return Some(path);
    }
    // Installed outside Program Files: FL records where in the registry.
    #[cfg(target_os = "windows")]
    {
        for path in crate::fl_windows::fl_registry_paths() {
            for exe in [path.clone(), path.join("FL64.exe"), path.join("FL.exe")] {
                let name = exe.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
                if (name == "fl64.exe" || name == "fl.exe") && exe.is_file() {
                    tracing::info!(?exe, "FL Studio exe located (registry)");
                    return Some(exe);
                }
            }
        }
        // Last resort: the path of FL if it is running right now — wherever it
        // was installed.
        if let Some(path) = crate::fl_windows::fl_running().then(crate::fl_windows::fl_process_path).flatten() {
            tracing::info!(?path, "FL Studio exe located (running process)");
            return Some(path);
        }
        tracing::info!("FL Studio exe NOT found (Program Files glob + registry + running process all empty)");
    }
    None
}

/// FL Studio's user data folder (the "Image-Line" folder holding
/// "FL Studio/Settings"). FL lets users move it away from Documents and
/// Documents itself may be redirected (OneDrive), so every known place is
/// tried. When FL is installed but was never opened there is no folder yet:
/// FL's default is used, and the link creates what it needs there.
pub(crate) fn fl_user_data(app: &tauri::AppHandle) -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    for path in crate::fl_windows::fl_registry_paths() {
        roots.push(path.clone());
        if let Some(parent) = path.parent() {
            roots.push(parent.to_path_buf());
        }
    }
    let default = app.path().document_dir().ok().map(|d| d.join("Image-Line"));
    roots.extend(default.clone());
    if let Ok(home) = app.path().home_dir() {
        roots.push(home.join("Documents").join("Image-Line"));
    }
    if let Some(one_drive) = std::env::var_os("OneDrive") {
        roots.push(PathBuf::from(one_drive).join("Documents").join("Image-Line"));
    }
    roots
        .into_iter()
        .find(|root| root.join("FL Studio").join("Settings").is_dir())
        .or_else(|| fl_studio_path(app).and(default.clone()))
        // Windows: FL runs, or registered itself, somewhere its program file
        // cannot be read from (started as administrator, for example). Its
        // folder is still the default one.
        .or_else(|| {
            #[cfg(target_os = "windows")]
            if crate::fl_windows::fl_installed() || crate::fl_windows::fl_running() {
                return default;
            }
            None
        })
}

/// FL Studio's settings folder ("…/FL Studio/Settings"), see `fl_user_data`.
pub(crate) fn fl_settings_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    fl_user_data(app).map(|root| root.join("FL Studio").join("Settings"))
}

pub(crate) fn fl_scripts_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    fl_settings_dir(app).map(|settings| settings.join("Piano roll scripts"))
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
