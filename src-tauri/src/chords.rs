//! Chords from bass: finds the DAWs installed on this computer (macOS and
//! Windows) with their own app icons, writes the generated chords as MIDI files
//! (`<data>/Chords/`), opens them in a DAW, drags them out, and installs the FL
//! Studio piano roll script. The chords themselves are computed in the UI
//! (src/lib/chords), so this module only deals with files and apps.

use crate::{err, Response, State};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Command,
};
use tauri::Manager;

const FL_SCRIPT: &str = include_str!("../resources/r9-bass-to-chords.pyscript");
const FL_SCRIPT_NAME: &str = "R9 Bass to Chords.pyscript";
const MAX_MIDI_BYTES: u64 = 4 * 1024 * 1024;

/// Where a DAW is installed. A path component may contain one `*`.
struct KnownDaw {
    id: &'static str,
    name: &'static str,
    /// Relative to /Applications and ~/Applications.
    mac: &'static [&'static str],
    /// Relative to a Windows root: `pf` = Program Files, `pd` = ProgramData.
    windows: &'static [(&'static str, &'static str)],
    /// Whether the app opens a .mid file handed to it (otherwise: drag it in).
    opens_midi: bool,
}

const DAWS: &[KnownDaw] = &[
    KnownDaw {
        id: "fl-studio",
        name: "FL Studio",
        mac: &["FL Studio*.app"],
        windows: &[("pf", "Image-Line/FL Studio*/FL64.exe"), ("pf", "Image-Line/FL Studio*/FL.exe")],
        opens_midi: true,
    },
    KnownDaw {
        id: "ableton-live",
        name: "Ableton Live",
        mac: &["Ableton Live*.app"],
        windows: &[("pd", "Ableton/Live*/Program/Ableton Live*.exe")],
        opens_midi: false,
    },
    KnownDaw {
        id: "logic-pro",
        name: "Logic Pro",
        mac: &["Logic Pro*.app"],
        windows: &[],
        opens_midi: true,
    },
    KnownDaw {
        id: "garageband",
        name: "GarageBand",
        mac: &["GarageBand.app"],
        windows: &[],
        opens_midi: true,
    },
    KnownDaw {
        id: "bitwig",
        name: "Bitwig Studio",
        mac: &["Bitwig Studio*.app"],
        windows: &[("pf", "Bitwig Studio/Bitwig Studio.exe"), ("pf", "Bitwig Studio/*/Bitwig Studio.exe")],
        opens_midi: false,
    },
    KnownDaw {
        id: "cubase",
        name: "Cubase",
        mac: &["Cubase*.app"],
        windows: &[("pf", "Steinberg/Cubase*/Cubase*.exe")],
        opens_midi: true,
    },
    KnownDaw {
        id: "studio-one",
        name: "Studio One",
        mac: &["Studio One*.app"],
        windows: &[("pf", "PreSonus/Studio One*/Studio One.exe"), ("pf", "Fender/Studio One*/Studio One.exe")],
        opens_midi: true,
    },
    KnownDaw {
        id: "reaper",
        name: "REAPER",
        mac: &["REAPER*.app"],
        windows: &[("pf", "REAPER (x64)/reaper.exe"), ("pf", "REAPER/reaper.exe")],
        opens_midi: true,
    },
    KnownDaw {
        id: "pro-tools",
        name: "Pro Tools",
        mac: &["Pro Tools*.app"],
        windows: &[("pf", "Avid/Pro Tools/ProTools.exe")],
        opens_midi: false,
    },
    KnownDaw {
        id: "reason",
        name: "Reason",
        mac: &["Reason*.app"],
        windows: &[("pf", "Reason Studios/Reason*/Reason.exe")],
        opens_midi: false,
    },
];

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Daw {
    id: String,
    name: String,
    installed: bool,
    path: Option<String>,
    /// The app's own icon as a PNG data URL (None: not installed or unavailable).
    icon: Option<String>,
    opens_midi: bool,
}

fn chords_dir(state: &State) -> PathBuf {
    state.library.config.data_dir.join("Chords")
}

/// Only MIDI files this page wrote may be opened, dragged, saved or revealed.
fn guard(state: &State, path: &Path) -> Result<PathBuf> {
    let root = chords_dir(state);
    std::fs::create_dir_all(&root)?;
    let root = root.canonicalize()?;
    let path = path.canonicalize().context("MIDI file not found")?;
    ensure!(path.starts_with(&root), "Not a chords MIDI file");
    ensure!(is_midi(&path), "Not a MIDI file");
    Ok(path)
}

fn is_midi(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi"))
}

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

#[tauri::command]
pub async fn chords_daws(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<Vec<Daw>> {
    let state = state.inner().clone();
    crate::blocking(move || {
        Ok(DAWS
            .iter()
            .map(|daw| {
                let path = locate(daw, &app);
                let icon = path.as_deref().and_then(|p| icon_data_url(&state, p));
                Daw {
                    id: daw.id.into(),
                    name: daw.name.into(),
                    installed: path.is_some(),
                    path: path.map(|p| p.to_string_lossy().into_owned()),
                    icon,
                    opens_midi: daw.opens_midi,
                }
            })
            .collect())
    })
    .await
}

pub(crate) fn fl_studio_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    DAWS.iter().find(|d| d.id == "fl-studio").and_then(|daw| locate(daw, app))
}

fn find_daw(app: &tauri::AppHandle, id: &str) -> Result<(&'static KnownDaw, PathBuf)> {
    let daw = DAWS.iter().find(|d| d.id == id).context("Unknown DAW")?;
    let path = locate(daw, app).with_context(|| format!("{} is not installed", daw.name))?;
    Ok((daw, path))
}

fn launch(app_path: &Path, file: Option<&Path>) -> Result<()> {
    if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/bin/open");
        command.arg("-a").arg(app_path);
        if let Some(file) = file {
            command.arg(file);
        }
        let status = command.status()?;
        ensure!(status.success(), "macOS could not open the app");
    } else {
        let mut command = Command::new(app_path);
        if let Some(file) = file {
            command.arg(file);
        }
        if let Some(dir) = app_path.parent() {
            command.current_dir(dir);
        }
        command.spawn()?;
    }
    Ok(())
}

/// Start a DAW, optionally with a chords MIDI file it can open.
#[tauri::command]
pub async fn chords_open_in_daw(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    id: String,
    path: Option<String>,
) -> Response<()> {
    let state = state.inner().clone();
    crate::blocking(move || {
        let (daw, app_path) = find_daw(&app, &id)?;
        let file = match path {
            Some(p) if daw.opens_midi => Some(guard(&state, Path::new(&p))?),
            _ => None,
        };
        launch(&app_path, file.as_deref())
    })
    .await
}

fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_()#".contains(c) { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cleaned: String = cleaned.chars().take(60).collect();
    if cleaned.is_empty() {
        "R9 Chords".into()
    } else {
        cleaned
    }
}

/// Save generated chords as `<data>/Chords/<name>.mid`; returns the path.
#[tauri::command]
pub async fn chords_write_midi(state: tauri::State<'_, State>, name: String, bytes: Vec<u8>) -> Response<String> {
    if bytes.len() as u64 > MAX_MIDI_BYTES || !bytes.starts_with(b"MThd") {
        return Err("Not a MIDI file".into());
    }
    let dir = chords_dir(&state);
    crate::blocking(move || {
        std::fs::create_dir_all(&dir)?;
        let base = safe_name(&name);
        let mut path = dir.join(format!("{base}.mid"));
        let mut n = 2;
        // Same content: reuse the file (dragging twice should not pile up copies).
        while path.exists() && std::fs::read(&path).ok().as_deref() != Some(&bytes[..]) {
            path = dir.join(format!("{base} {n}.mid"));
            n += 1;
        }
        std::fs::write(&path, &bytes)?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

#[derive(Serialize)]
pub struct MidiPick {
    name: String,
    bytes: Vec<u8>,
}

fn read_midi_file(path: &Path) -> Result<MidiPick> {
    ensure!(is_midi(path), "Choose a .mid file");
    let size = std::fs::metadata(path)?.len();
    ensure!(size <= MAX_MIDI_BYTES, "The MIDI file is too large");
    let bytes = std::fs::read(path)?;
    ensure!(bytes.starts_with(b"MThd"), "Not a MIDI file");
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    Ok(MidiPick { name, bytes })
}

#[tauri::command]
pub async fn chords_pick_midi() -> Response<Option<MidiPick>> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("Choose a bass MIDI file")
        .add_filter("MIDI", &["mid", "midi"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };
    let path = file.path().to_path_buf();
    crate::blocking(move || read_midi_file(&path).map(Some)).await
}

/// A file dropped on the window (native drop gives real paths).
#[tauri::command]
pub async fn chords_read_midi(path: String) -> Response<MidiPick> {
    crate::blocking(move || read_midi_file(Path::new(&path))).await
}

#[tauri::command]
pub async fn chords_save_midi(state: tauri::State<'_, State>, path: String) -> Response<Option<String>> {
    let source = guard(&state, Path::new(&path)).map_err(err)?;
    let name = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(target) = rfd::AsyncFileDialog::new()
        .set_title("Save chords MIDI")
        .set_file_name(&name)
        .add_filter("MIDI", &["mid"])
        .save_file()
        .await
    else {
        return Ok(None);
    };
    let target = target.path().to_path_buf();
    crate::blocking(move || {
        std::fs::copy(&source, &target)?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
}

#[tauri::command]
pub fn chords_reveal(state: tauri::State<'_, State>, path: String) -> Response<()> {
    let path = guard(&state, Path::new(&path)).map_err(err)?;
    if cfg!(target_os = "macos") {
        Command::new("/usr/bin/open").arg("-R").arg(&path).status().map_err(err)?;
        return Ok(());
    }
    if cfg!(target_os = "windows") {
        Command::new("explorer.exe").arg(format!("/select,{}", path.display())).spawn().map_err(err)?;
        return Ok(());
    }
    open::that(path.parent().unwrap_or(&path)).map_err(err)
}

#[tauri::command]
pub async fn start_chords_drag(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: tauri::State<'_, State>,
    path: String,
    gesture_id: String,
) -> Response<Value> {
    if uuid::Uuid::parse_str(&gesture_id).is_err() {
        return Err("Invalid drag gesture".into());
    }
    let path = guard(&state, Path::new(&path)).map_err(err)?;
    *state.drag.lock().map_err(err)? = Some((gesture_id.clone(), false));
    let icon = state.library.config.data_dir.join("drag-icon.png");
    let intent = state.drag.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let active = intent
            .lock()
            .ok()
            .and_then(|v| v.clone())
            .is_some_and(|(g, cancelled)| g == gesture_id && !cancelled);
        #[cfg(target_os = "macos")]
        let pressed = objc2_app_kit::NSEvent::pressedMouseButtons() & 1 == 1;
        #[cfg(not(target_os = "macos"))]
        let pressed = true;
        if !active || !pressed {
            let _ = tx.send(Ok(json!({"status": "prepared"})));
            return;
        }
        let result = drag::start_drag(
            &window,
            drag::DragItem::Files(vec![path]),
            drag::Image::File(icon),
            |_, _| {},
            drag::Options {
                mode: drag::DragMode::Copy,
                ..Default::default()
            },
        )
        .map(|_| json!({"status": "started"}))
        .map_err(err);
        let _ = tx.send(result);
    })
    .map_err(err)?;
    rx.await.map_err(err)?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlScript {
    /// FL Studio's user settings folder exists (FL has been run on this computer).
    fl_found: bool,
    installed: bool,
    up_to_date: bool,
    path: Option<String>,
}

pub(crate) fn fl_scripts_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    // Documents may live elsewhere (e.g. OneDrive on Windows): ask the system.
    let documents = app.path().document_dir().ok()?;
    Some(documents.join("Image-Line").join("FL Studio").join("Settings").join("Piano roll scripts"))
}

fn fl_status(app: &tauri::AppHandle) -> FlScript {
    let Some(dir) = fl_scripts_dir(app) else {
        return FlScript { fl_found: false, installed: false, up_to_date: false, path: None };
    };
    let fl_found = dir.parent().is_some_and(|settings| settings.is_dir());
    // Top level of the scripts menu: Tools > Scripts > R9 Bass to Chords.
    let file = dir.join(FL_SCRIPT_NAME);
    let current = std::fs::read_to_string(&file).ok();
    FlScript {
        fl_found,
        installed: current.is_some(),
        up_to_date: current.as_deref() == Some(FL_SCRIPT),
        path: Some(file.to_string_lossy().into_owned()),
    }
}

#[tauri::command]
pub async fn chords_fl_script(app: tauri::AppHandle) -> Response<FlScript> {
    crate::blocking(move || Ok(fl_status(&app))).await
}

/// Copy the script into FL Studio's user scripts (Tools > Scripts > R9 Bass to Chords).
/// Keep the piano roll script installed and current without the user asking
/// (only when FL Studio's settings folder exists).
pub fn auto_install_fl_script(app: &tauri::AppHandle) {
    let status = fl_status(app);
    if status.fl_found && !status.up_to_date {
        match install_fl_script(app) {
            Ok(_) => tracing::info!("Installed R9 Bass to Chords into FL Studio"),
            Err(error) => tracing::warn!(%error, "Could not install the FL Studio script"),
        }
    }
}

fn install_fl_script(app: &tauri::AppHandle) -> Result<FlScript> {
    let dir = fl_scripts_dir(app).context("Documents folder not found")?;
    ensure!(
        dir.parent().is_some_and(|settings| settings.is_dir()),
        "FL Studio settings not found. Open FL Studio once, then try again."
    );
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(FL_SCRIPT_NAME), FL_SCRIPT)?;
    // Earlier versions installed into an "R9" sub menu; keep one entry only.
    let old = dir.join("R9").join(FL_SCRIPT_NAME);
    if old.is_file() {
        std::fs::remove_file(old).ok();
    }
    Ok(fl_status(app))
}

#[tauri::command]
pub async fn chords_install_fl_script(app: tauri::AppHandle) -> Response<FlScript> {
    crate::blocking(move || install_fl_script(&app)).await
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

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_name("../../etc/passwd"), "etc passwd");
        assert_eq!(safe_name("Am F C G (EDM)"), "Am F C G (EDM)");
        assert_eq!(safe_name("   "), "R9 Chords");
    }

    #[test]
    fn embedded_script_is_the_piano_roll_script() {
        assert!(FL_SCRIPT.contains("def createDialog():"));
        assert!(FL_SCRIPT.contains("def apply(form):"));
        assert!(FL_SCRIPT.contains("import flpianoroll as flp"));
    }

    #[test]
    fn every_daw_has_a_way_to_be_found() {
        for daw in DAWS {
            assert!(!daw.mac.is_empty() || !daw.windows.is_empty(), "{}", daw.id);
            for (root, _) in daw.windows {
                assert!(*root == "pf" || *root == "pd", "{}", daw.id);
            }
        }
    }
}
