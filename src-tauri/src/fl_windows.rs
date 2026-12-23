//! Windows: the FL Studio link sets itself up with one click.
//!
//! Windows has no virtual MIDI ports of its own, so the link uses loopMIDI
//! (Tobias Erichsen). R9-CLOUD does not ship it: it downloads the official
//! installer when the user asks, checks its signature, and runs it.
//!
//! On Windows 11 25H2+ the native Windows MIDI Services provide app-to-app
//! loopback, so setup tries that first (`configure_midi_services`, no install)
//! and falls back to loopMIDI when the `midi` console is absent or its ports do
//! not appear. Either way the port names are the same, so nothing else changes.
//!
//! How loopMIDI keeps its ports (read from loopMIDI 1.0.16.27, Dec 2026):
//! - `HKCU\Software\Tobias Erichsen\loopMIDI\Ports`: one REG_DWORD value per
//!   port, named after the port. loopMIDI creates a port for every value name
//!   when it starts, and on exit deletes the key and writes its own list back,
//!   so the list is changed only while loopMIDI is closed.
//! - Autostart is the Run value "loopMIDI" = "\"<path to loopMIDI.exe>\"";
//!   "Start minimized" is the DWORD `StartMinimized` next to `Ports`.
//! - The installer is a WiX Burn bundle (standard UI: /quiet /norestart),
//!   per-machine (one UAC prompt), into Program Files (x86)\Tobias Erichsen\loopMIDI.
//!
//! FL Studio keeps its MIDI devices in `HKCU\Software\Image-Line\FL Studio NN\
//! Devices\MIDI input|MIDI output\<port>` as text values: the same tree that
//! reg.xml mirrors on macOS (see `fl_devices`). The app sends chords to the
//! "R9 Chords" port, which FL reads with the Link script; the script replies on
//! FL's output with the same port number, which must be "R9 Chords Reply".

// The planning below is plain data, built and tested on every platform; only
// Windows uses it.
#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use crate::fl_link::{PORT_NAME, REPLY_PORT_NAME};
use std::collections::BTreeMap;

/// The two loopMIDI ports the link needs, in order.
pub const PORTS: [&str; 2] = [PORT_NAME, REPLY_PORT_NAME];
pub const LOOPMIDI_KEY: &str = r"Software\Tobias Erichsen\loopMIDI";
pub const LOOPMIDI_ZIP: &str = "https://www.tobias-erichsen.de/wp-content/uploads/2020/01/loopMIDISetup_1_0_16_27.zip";
/// SHA-256 of the zip above. A newer zip is still accepted when its installer
/// carries a valid signature by Tobias Erichsen.
pub const LOOPMIDI_ZIP_SHA256: &str = "975399eb76e2c5a1d553ecd8975ab361261ccab8fd9412b8060b19877cb4e0d5";
pub const LOOPMIDI_SIGNER: &str = "Tobias Erichsen";

/// The link's ports that are not in loopMIDI's list yet (names compare without case).
pub fn missing_ports(existing: &[String]) -> Vec<&'static str> {
    PORTS
        .into_iter()
        .filter(|want| !existing.iter().any(|have| have.eq_ignore_ascii_case(want)))
        .collect()
}

/// One FL device section: device name to its values.
pub type Section = BTreeMap<String, BTreeMap<String, String>>;

/// FL's devices for one FL version.
#[derive(Default, Debug, Clone)]
pub struct Devices {
    pub input: Section,
    pub output: Section,
}

/// A text value FL should have: `Devices\<section>\<device>` gets `name` = `value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub section: &'static str,
    pub device: &'static str,
    pub name: &'static str,
    pub value: String,
}

fn port_of(values: Option<&BTreeMap<String, String>>) -> Option<i64> {
    values?.get("Port")?.parse::<i64>().ok().filter(|p| *p >= 0)
}

/// What to change in FL's devices so the Link works: the "R9 Chords" input on
/// the Link script, the "R9 Chords Reply" output on the same port number, and
/// no other output on that number (replies sent to the "R9 Chords" output
/// would loop back into FL). Values the user set that do not matter are kept.
pub fn plan_devices(d: &Devices) -> Vec<Write> {
    let own = port_of(d.input.get(PORT_NAME)).or_else(|| port_of(d.output.get(REPLY_PORT_NAME)));
    let used: Vec<i64> = d
        .input
        .iter()
        .filter(|(name, _)| name.as_str() != PORT_NAME)
        .chain(d.output.iter().filter(|(name, _)| name.as_str() != REPLY_PORT_NAME && name.as_str() != PORT_NAME))
        .filter_map(|(_, values)| port_of(Some(values)))
        .collect();
    let port = own.unwrap_or_else(|| (200..=254).rev().find(|p| !used.contains(p)).unwrap_or(236));
    let mut writes = Vec::new();
    for (section, device, have) in [
        ("MIDI input", PORT_NAME, d.input.get(PORT_NAME)),
        ("MIDI output", REPLY_PORT_NAME, d.output.get(REPLY_PORT_NAME)),
    ] {
        for (name, want) in crate::fl_devices::wanted(section, port) {
            let current = have.and_then(|v| v.get(name));
            let fix = match current {
                None => true,
                Some(current) => crate::fl_devices::must_match(section, name) && current != &want,
            };
            if fix {
                writes.push(Write { section, device, name, value: want });
            }
        }
    }
    // The "R9 Chords" command cable has an OUTPUT side too (loopMIDI ports are
    // bidirectional). FL links a controller's reply output by port number, so if
    // this output carries ANY real port — not only when it happens to share the
    // reply port right now — FL can send the script's reply here instead of to
    // "R9 Chords Reply"; it then loops back into FL and never reaches R9
    // ("Waiting for FL Studio" forever). FL often assigns this output a port only
    // after the first setup, so force it off whenever it is enabled at all.
    if port_of(d.output.get(PORT_NAME)).is_some() {
        writes.push(Write { section: "MIDI output", device: PORT_NAME, name: "Port", value: "-1".into() });
    }
    // The reply cable is for R9 only. FL can turn its input side on by itself;
    // the script's answers would then come back into FL as a controller.
    if d.input.get(REPLY_PORT_NAME).and_then(|v| v.get("Enabled")).is_some_and(|v| v == "1") {
        writes.push(Write { section: "MIDI input", device: REPLY_PORT_NAME, name: "Enabled", value: "0".into() });
    }
    writes
}

#[cfg(target_os = "windows")]
pub use imp::*;

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use anyhow::{bail, ensure, Context, Result};
    use sha2::{Digest, Sha256};
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::{Duration, Instant};
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
    use winreg::RegKey;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    fn hidden(program: &str) -> Command {
        let mut command = Command::new(program);
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }

    fn running(image: &str) -> bool {
        hidden("tasklist.exe")
            .args(["/FI", &format!("IMAGENAME eq {image}"), "/NH", "/FO", "CSV"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains(&image.to_ascii_lowercase()))
            .unwrap_or(true) // unsure: treat as running and leave settings alone
    }

    pub fn fl_running() -> bool {
        running("FL64.exe") || running("FL.exe")
    }

    /// FL Studio's executable path while it is running (FL64.exe/FL.exe), read
    /// from the live process. The most reliable way to find FL: it works no
    /// matter where FL was installed (another drive, a per-user folder), as long
    /// as FL is open. Path travels in stdout, never inside the script text.
    pub fn fl_process_path() -> Option<PathBuf> {
        let out = hidden("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "Get-Process -Name FL64,FL -ErrorAction SilentlyContinue | \
                 Select-Object -First 1 -ExpandProperty Path",
            ])
            .output()
            .ok()?;
        let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        let found = path.is_file();
        tracing::info!(?path, found, "FL Studio running-process path");
        found.then_some(path)
    }

    /// loopMIDI.exe, when installed.
    pub fn loopmidi_exe() -> Option<PathBuf> {
        ["ProgramFiles(x86)", "ProgramFiles"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|dir| PathBuf::from(dir).join(r"Tobias Erichsen\loopMIDI\loopMIDI.exe"))
            .find(|p| p.is_file())
    }

    /// Downloads the official loopMIDI installer, checks it, and runs it
    /// (Windows asks once for permission to install).
    pub async fn install_loopmidi(work: &Path) -> Result<()> {
        let bytes = crate::stems::assets::download_client()
            .get(LOOPMIDI_ZIP)
            .send()
            .await
            .context("Cannot reach the loopMIDI download")?
            .error_for_status()
            .context("The loopMIDI download is not available")?
            .bytes()
            .await?;
        let pinned = hex::encode(Sha256::digest(&bytes)) == LOOPMIDI_ZIP_SHA256;
        std::fs::create_dir_all(work)?;
        let setup = work.join("loopMIDISetup.exe");
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).context("The loopMIDI download is damaged")?;
        let index = (0..archive.len())
            .find(|&i| archive.by_index(i).is_ok_and(|f| f.name().to_ascii_lowercase().ends_with("setup.exe")))
            .context("The loopMIDI download has no installer")?;
        std::io::copy(&mut archive.by_index(index)?, &mut std::fs::File::create(&setup)?)?;
        // Paths travel in environment variables, never inside the script text.
        let check = hidden("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "$s = Get-AuthenticodeSignature -LiteralPath $env:R9_SETUP; \"$($s.Status)|$($s.SignerCertificate.Subject)\"",
            ])
            .env("R9_SETUP", &setup)
            .output()?;
        let verdict = String::from_utf8_lossy(&check.stdout).trim().to_string();
        let signed = verdict.starts_with("Valid|") && verdict.contains(&format!("CN={LOOPMIDI_SIGNER}"));
        tracing::info!(pinned, %verdict, "loopMIDI installer checked");
        ensure!(signed, "The loopMIDI installer is not signed by {LOOPMIDI_SIGNER}; it was not run");
        let run = hidden("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "$p = Start-Process -FilePath $env:R9_SETUP -ArgumentList '/quiet','/norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            ])
            .env("R9_SETUP", &setup)
            .status()?;
        let _ = std::fs::remove_file(&setup);
        match run.code() {
            Some(0) | Some(3010) => {}
            Some(1602) | Some(1223) => bail!("Installing loopMIDI was cancelled"),
            code => bail!("The loopMIDI installer stopped (code {})", code.unwrap_or(-1)),
        }
        ensure!(loopmidi_exe().is_some(), "loopMIDI was not installed");
        Ok(())
    }

    fn port_names(key: &RegKey) -> Vec<String> {
        key.enum_values().filter_map(|v| v.ok().map(|(name, _)| name)).collect()
    }

    /// Adds the link's ports to loopMIDI, turns on its autostart (minimized)
    /// the first time, and starts it. loopMIDI is closed first when it is
    /// running and a port is missing, because it rewrites its list on exit.
    pub fn configure_loopmidi(exe: &Path) -> Result<bool> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let existing = hkcu.open_subkey(format!(r"{LOOPMIDI_KEY}\Ports")).map(|k| port_names(&k)).unwrap_or_default();
        let missing = missing_ports(&existing);
        if !missing.is_empty() {
            if running("loopMIDI.exe") {
                let _ = hidden("taskkill.exe").args(["/IM", "loopMIDI.exe"]).status();
                let since = Instant::now();
                while running("loopMIDI.exe") && since.elapsed() < Duration::from_secs(10) {
                    std::thread::sleep(Duration::from_millis(300));
                }
                if running("loopMIDI.exe") {
                    let _ = hidden("taskkill.exe").args(["/F", "/IM", "loopMIDI.exe"]).status();
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
            let (ports, _) = hkcu.create_subkey(format!(r"{LOOPMIDI_KEY}\Ports"))?;
            for name in &missing {
                ports.set_value(name, &1u32)?;
            }
            let (settings, _) = hkcu.create_subkey(LOOPMIDI_KEY)?;
            if settings.get_raw_value("StartMinimized").is_err() {
                settings.set_value("StartMinimized", &1u32)?;
            }
            let (run, _) = hkcu.create_subkey(RUN_KEY)?;
            if run.get_raw_value("loopMIDI").is_err() {
                run.set_value("loopMIDI", &format!("\"{}\"", exe.display()))?;
            }
            tracing::info!(?missing, "Added the R9 Chords ports to loopMIDI");
        }
        if !running("loopMIDI.exe") {
            Command::new(exe).spawn().context("Could not start loopMIDI")?;
        }
        Ok(!missing.is_empty())
    }

    // ---- Windows 11 MIDI Services (native app-to-app loopback) ----
    //
    // Windows 11 25H2+ ships Windows MIDI Services, whose console (`midi`) can
    // create a "basic loopback": one named MIDI 1.0 endpoint whose output feeds
    // its own input — the same single-named cable loopMIDI provides, with no
    // third-party driver. Legacy apps (midir and FL both use WinMM) see it as an
    // input and an output port carrying that name, so the port names below match
    // what `open_ports` and FL's `plan_devices` already expect ("R9 Chords",
    // "R9 Chords Reply"); nothing downstream changes. When the console is absent
    // (older Windows) or a port does not appear, setup falls back to loopMIDI.

    /// The Windows MIDI Services console, on PATH when MIDI Services is installed.
    const MIDI_CONSOLE: &str = "midi";

    /// True when the `midi` console is present (Win11 25H2+ with MIDI Services):
    /// checked by running `midi --version`.
    pub fn midi_services_available() -> bool {
        hidden(MIDI_CONSOLE)
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Names of the link's basic loopbacks the MIDI service already has
    /// (best-effort read of `midi basic-loopback list`; empty when the console
    /// is absent or its output cannot be read).
    fn midi_services_ports() -> Vec<String> {
        let Ok(out) = hidden(MIDI_CONSOLE).args(["basic-loopback", "list"]).output() else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        PORTS.into_iter().filter(|name| text.contains(name)).map(String::from).collect()
    }

    /// Creates the link's two ports as persistent Windows MIDI Services basic
    /// loopbacks. Idempotent: a port already present is left alone. Returns true
    /// only when every missing port was created, so the caller can fall back to
    /// loopMIDI otherwise.
    pub fn configure_midi_services() -> Result<bool> {
        let existing = midi_services_ports();
        let mut all_ok = true;
        for name in PORTS {
            if existing.iter().any(|have| have.eq_ignore_ascii_case(name)) {
                continue;
            }
            let out = hidden(MIDI_CONSOLE)
                .args(["basic-loopback", "create", "--name", name, "--save-to-config"])
                .output()
                .context("The Windows MIDI Services console (midi) could not be run")?;
            if out.status.success() {
                tracing::info!(name, "Created a Windows MIDI Services basic loopback");
            } else {
                all_ok = false;
                tracing::warn!(
                    name,
                    code = ?out.status.code(),
                    err = %String::from_utf8_lossy(&out.stderr),
                    "midi basic-loopback create failed"
                );
            }
        }
        Ok(all_ok)
    }

    fn read_section(devices: &RegKey, section: &str) -> Section {
        let mut out = Section::new();
        let Ok(key) = devices.open_subkey_with_flags(section, KEY_READ) else { return out };
        for device in key.enum_keys().flatten() {
            let Ok(dk) = key.open_subkey_with_flags(&device, KEY_READ) else { continue };
            // FL keeps every device value as text (REG_SZ).
            let values = dk
                .enum_values()
                .flatten()
                .filter_map(|(name, _)| dk.get_value::<String, _>(&name).ok().map(|value| (name, value)))
                .collect();
            out.insert(device, values);
        }
        out
    }

    /// Files FL lists as recent (projects, and samples from its browser), of
    /// every FL version. The registry holds what reg.xml does on a Mac.
    pub fn fl_recent_files() -> Vec<PathBuf> {
        fn walk(key: &RegKey, depth: usize, out: &mut Vec<PathBuf>) {
            for (name, _) in key.enum_values().flatten() {
                let Ok(value) = key.get_value::<String, _>(&name) else { continue };
                let path = PathBuf::from(value.trim().trim_matches('"'));
                let known = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("flp")) || r9_cloud_library::flp::is_audio(&path);
                if known && path.is_absolute() && !out.contains(&path) {
                    out.push(path);
                }
            }
            if depth > 0 {
                for sub in key.enum_keys().flatten() {
                    if let Ok(sub) = key.open_subkey_with_flags(&sub, KEY_READ) {
                        walk(&sub, depth - 1, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(r"Software\Image-Line", KEY_READ) {
            walk(&key, 6, &mut out);
        }
        out
    }

    /// Paths FL Studio recorded in the registry: its shared paths (user data
    /// folder, program) and the install folders of FL Studio's uninstall
    /// entries. Callers check which of them exist.
    pub fn fl_registry_paths() -> Vec<PathBuf> {
        use winreg::enums::HKEY_LOCAL_MACHINE;
        let mut out = Vec::new();
        let clean = |value: String| PathBuf::from(value.trim().trim_matches('"'));
        // Most reliable across versions (FL 2024/2025 included): FL registers the
        // full path of its executable under App Paths, wherever it is installed.
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            for app_path in [
                r"Software\Microsoft\Windows\CurrentVersion\App Paths\FL64.exe",
                r"Software\Microsoft\Windows\CurrentVersion\App Paths\FL.exe",
                r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths\FL64.exe",
                r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths\FL.exe",
            ] {
                if let Ok(key) = RegKey::predef(root).open_subkey_with_flags(app_path, KEY_READ) {
                    if let Ok(value) = key.get_value::<String, _>("") {
                        if !value.trim().is_empty() {
                            out.push(clean(value));
                        }
                    }
                }
            }
        }
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            if let Ok(key) = RegKey::predef(root).open_subkey_with_flags(r"Software\Image-Line\Shared\Paths", KEY_READ) {
                for (name, _) in key.enum_values().flatten() {
                    if let Ok(value) = key.get_value::<String, _>(&name) {
                        if !value.trim().is_empty() {
                            out.push(clean(value));
                        }
                    }
                }
            }
            for uninstall in [
                r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
                r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            ] {
                let Ok(key) = RegKey::predef(root).open_subkey_with_flags(uninstall, KEY_READ) else { continue };
                for sub in key.enum_keys().flatten() {
                    let Ok(entry) = key.open_subkey_with_flags(&sub, KEY_READ) else { continue };
                    let name: String = entry.get_value("DisplayName").unwrap_or_default();
                    if name.starts_with("FL Studio") {
                        if let Ok(location) = entry.get_value::<String, _>("InstallLocation") {
                            if !location.trim().is_empty() {
                                out.push(clean(location));
                            }
                        }
                        // DisplayIcon points straight at the executable ("…\FL64.exe,0").
                        if let Ok(icon) = entry.get_value::<String, _>("DisplayIcon") {
                            let exe = icon.split(',').next().unwrap_or(&icon);
                            if !exe.trim().is_empty() {
                                out.push(clean(exe.to_string()));
                            }
                        }
                    }
                }
            }
        }
        tracing::info!(count = out.len(), paths = ?out, "FL Studio registry paths");
        out
    }

    /// True when FL Studio is present at all: any Image-Line "FL Studio *" key in
    /// the registry, or an executable we can locate. Lets the chords page show FL
    /// as found even before FL has written MIDI devices or been opened once.
    pub fn fl_installed() -> bool {
        let registered = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(r"Software\Image-Line", KEY_READ)
            .map(|k| k.enum_keys().flatten().any(|name| name.starts_with("FL Studio")))
            .unwrap_or(false);
        registered || !fl_registry_paths().is_empty()
    }

    /// FL versions on this computer that have MIDI device settings.
    pub fn fl_versions() -> Vec<String> {
        let Ok(image_line) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(r"Software\Image-Line", KEY_READ) else {
            return Vec::new();
        };
        image_line
            .enum_keys()
            .flatten()
            .filter(|k| k.starts_with("FL Studio") && image_line.open_subkey(format!(r"{k}\Devices")).is_ok())
            .collect()
    }

    /// Sets FL's devices for the Link while FL is closed (FL saves its own
    /// settings on exit). Before the first change, the device settings are
    /// exported to `backup_dir`. Returns true when something changed.
    pub fn configure_fl(backup_dir: &Path) -> Result<bool> {
        if fl_running() {
            return Ok(false);
        }
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let mut changed = false;
        for version in fl_versions() {
            let path = format!(r"Software\Image-Line\{version}\Devices");
            let devices = hkcu.open_subkey_with_flags(&path, KEY_READ)?;
            let plan = plan_devices(&Devices { input: read_section(&devices, "MIDI input"), output: read_section(&devices, "MIDI output") });
            if plan.is_empty() {
                continue;
            }
            let backup = backup_dir.join(format!("{} devices before R9.reg", version.replace(['\\', '/'], "_")));
            if !backup.exists() {
                std::fs::create_dir_all(backup_dir)?;
                let _ = hidden("reg.exe").args(["export", &format!(r"HKCU\{path}"), &backup.to_string_lossy(), "/y"]).status();
            }
            let devices = hkcu.open_subkey_with_flags(&path, KEY_READ | KEY_WRITE)?;
            for w in &plan {
                let (key, _) = devices.create_subkey(format!(r"{}\{}", w.section, w.device))?;
                key.set_value(w.name, &w.value)?;
            }
            let detail = plan.iter().map(|w| format!("{}/{}.{}={}", w.section, w.device, w.name, w.value)).collect::<Vec<_>>().join(", ");
            tracing::info!(%version, changes = plan.len(), %detail, "Set up R9 Chords in FL Studio's MIDI settings");
            changed = true;
        }
        Ok(changed)
    }

    /// Keep FL's devices right. `configure_fl` only acts while FL is closed, so
    /// poll quickly (every 3 s) whenever FL is open to catch the moment it quits
    /// and set up the R9 Chords device right away — the user then only has to
    /// reopen FL once, instead of waiting up to 30 s for the next check. While FL
    /// stays closed (already configured) fall back to a calm 30 s.
    pub fn watch(backup_dir: PathBuf) {
        std::thread::spawn(move || loop {
            let running = fl_running();
            if !running {
                if let Err(error) = configure_fl(&backup_dir) {
                    tracing::warn!(%error, "FL Studio MIDI settings not checked");
                }
            }
            std::thread::sleep(Duration::from_secs(if running { 3 } else { 30 }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn only_missing_ports_are_added() {
        assert_eq!(missing_ports(&[]), vec!["R9 Chords", "R9 Chords Reply"]);
        assert_eq!(missing_ports(&["loopMIDI Port".into(), "r9 chords".into()]), vec!["R9 Chords Reply"]);
        assert!(missing_ports(&["R9 Chords Reply".into(), "R9 Chords".into()]).is_empty());
    }

    #[test]
    fn a_new_fl_gets_both_devices_on_a_free_shared_port() {
        let mut d = Devices::default();
        d.input.insert("Launchkey".into(), values(&[("Port", "254")]));
        let plan = plan_devices(&d);
        let get = |section: &str, device: &str, name: &str| {
            plan.iter().find(|w| w.section == section && w.device == device && w.name == name).map(|w| w.value.clone())
        };
        assert_eq!(get("MIDI input", "R9 Chords", "Port").as_deref(), Some("253"));
        assert_eq!(get("MIDI input", "R9 Chords", "ScriptFolder").as_deref(), Some("R9 Chords Link"));
        assert_eq!(get("MIDI input", "R9 Chords", "Enabled").as_deref(), Some("1"));
        assert_eq!(get("MIDI output", "R9 Chords Reply", "Port").as_deref(), Some("253"));
    }

    #[test]
    fn a_working_setup_is_left_alone() {
        let mut d = Devices::default();
        d.input.insert(
            "R9 Chords".into(),
            values(&[("Type", "-3"), ("ScriptFolder", "R9 Chords Link"), ("IDString", "-"), ("ConnectionCounter", "4"), ("Port", "236"), ("Enabled", "1")]),
        );
        d.output.insert("R9 Chords Reply".into(), values(&[("Port", "236"), ("Sync", "1"), ("SendAllNotesOff", "1"), ("IDString", "-")]));
        assert_eq!(plan_devices(&d), vec![]);
    }

    /// What FL Studio 2026 had on a computer where the link never answered.
    #[test]
    fn fl_2026_reassigned_devices_are_put_right() {
        let mut d = Devices::default();
        d.input.insert(
            "R9 Chords".into(),
            values(&[("Type", "-3"), ("ScriptFolder", "R9 Chords Link"), ("IDString", "-"), ("ConnectionCounter", "33"), ("Port", "254"), ("Enabled", "1")]),
        );
        d.input.insert("R9 Chords Reply".into(), values(&[("Type", "0"), ("ScriptFolder", ""), ("Port", "254"), ("Enabled", "1")]));
        for device in ["R9 Chords", "R9 Chords Reply"] {
            d.output.insert(device.into(), values(&[("Port", "254"), ("Sync", "0"), ("SendAllNotesOff", "1"), ("IDString", "-")]));
        }
        assert_eq!(
            plan_devices(&d),
            vec![
                Write { section: "MIDI output", device: "R9 Chords", name: "Port", value: "-1".into() },
                Write { section: "MIDI input", device: "R9 Chords Reply", name: "Enabled", value: "0".into() },
            ]
        );
    }

    #[test]
    fn a_disabled_device_is_enabled_and_replies_do_not_loop_back() {
        let mut d = Devices::default();
        d.input.insert("R9 Chords".into(), values(&[("Port", "236"), ("Enabled", "0"), ("ScriptFolder", "")]));
        d.output.insert("R9 Chords".into(), values(&[("Port", "236")]));
        let plan = plan_devices(&d);
        assert!(plan.contains(&Write { section: "MIDI input", device: "R9 Chords", name: "Enabled", value: "1".into() }));
        assert!(plan.contains(&Write { section: "MIDI input", device: "R9 Chords", name: "ScriptFolder", value: "R9 Chords Link".into() }));
        assert!(plan.contains(&Write { section: "MIDI output", device: "R9 Chords Reply", name: "Port", value: "236".into() }));
        assert!(plan.contains(&Write { section: "MIDI output", device: "R9 Chords", name: "Port", value: "-1".into() }));
    }
}
