//! R9 Chords Link: the app talks to FL Studio's "R9 Chords Link" MIDI script.
//!
//! The app owns the settings and a system-wide shortcut. Pressing it sends the
//! settings and a "run" request as SysEx to FL; the MIDI script reads the bass of
//! the current pattern and writes chords into the next pattern, then replies.
//!
//! Ports: on macOS the app creates virtual MIDI ports named "R9 Chords" (FL sees
//! them as an input and an output, no IAC setup). Windows has no virtual ports
//! built in: create two loopMIDI ports named "R9 Chords" and "R9 Chords Reply"
//! (one per direction, so messages never loop back).
//!
//! SysEx: F0 7D 'R' '9' <kind> <JSON, ASCII> F7 (0x7D = non-commercial ID).

use crate::{err, Response, State};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager};

pub const PORT_NAME: &str = "R9 Chords";
#[cfg_attr(target_os = "macos", allow(dead_code))] // macOS uses virtual ports instead
pub const REPLY_PORT_NAME: &str = "R9 Chords Reply";
pub const DEFAULT_SHORTCUT: &str = "CommandOrControl+Shift+K";
const LINK_SCRIPT: &str = include_str!("../resources/device_R9ChordsLink.py");
const LINK_FOLDER: &str = "R9 Chords Link";
const LINK_FILE: &str = "device_R9ChordsLink.py";

pub const KIND_HELLO: u8 = 0x01;
pub const KIND_HELLO_REPLY: u8 = 0x02;
pub const KIND_RUN: u8 = 0x10;
pub const KIND_RUN_REPLY: u8 = 0x11;

/// SysEx carrying JSON. Non-ASCII characters are written as \u escapes so every
/// data byte stays below 0x80, as MIDI requires.
pub fn encode(kind: u8, payload: &Value) -> Vec<u8> {
    let text = serde_json::to_string(payload).unwrap_or_else(|_| "{}".into());
    let mut out = vec![0xF0, 0x7D, b'R', b'9', kind & 0x7F];
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c as u8);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.extend(format!("\\u{:04x}", unit).bytes());
            }
        }
    }
    out.push(0xF7);
    out
}

pub fn decode(message: &[u8]) -> Option<(u8, Value)> {
    if message.len() < 6 || message[..4] != [0xF0, 0x7D, b'R', b'9'] || *message.last()? != 0xF7 {
        return None;
    }
    let kind = message[4];
    let body = std::str::from_utf8(&message[5..message.len() - 1]).ok()?;
    Some((kind, serde_json::from_str(body).unwrap_or(Value::Null)))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct LinkSettings {
    /// Accelerator string, e.g. "CommandOrControl+Shift+K". Empty = no shortcut.
    pub shortcut: String,
    /// Engine options in the FL script's names (style, spice, rhythm, strict_key, ...).
    pub options: Value,
}

impl Default for LinkSettings {
    fn default() -> Self {
        Self {
            shortcut: DEFAULT_SHORTCUT.into(),
            options: json!({
                "style": "EDM / Future Bass",
                "spice": 0.0,
                "strict_key": true,
                "rhythm": "Follow bass",
                "change": "auto",
            }),
        }
    }
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LinkStatus {
    /// The app's MIDI ports are open.
    pub port_ready: bool,
    pub port_error: Option<String>,
    /// What FL's Link script reported in its last hello (None = not heard yet).
    pub fl: Option<Value>,
    /// Seconds since FL last answered.
    pub seen_ago: Option<f64>,
    pub last_run: Option<Value>,
    pub shortcut: String,
    pub shortcut_error: Option<String>,
    pub script_installed: bool,
    pub script_up_to_date: bool,
}

struct Ports {
    out: midir::MidiOutputConnection,
    _input: midir::MidiInputConnection<()>,
}

#[derive(Default)]
struct Shared {
    ports: Option<Ports>,
    port_error: Option<String>,
    fl: Option<Value>,
    seen: Option<Instant>,
    last_run: Option<Value>,
    shortcut_error: Option<String>,
    replies: Vec<(u8, Value)>,
}

fn shared() -> &'static Arc<Mutex<Shared>> {
    static SHARED: OnceLock<Arc<Mutex<Shared>>> = OnceLock::new();
    SHARED.get_or_init(Default::default)
}

fn on_message(message: &[u8], app: &tauri::AppHandle) {
    let Some((kind, payload)) = decode(message) else { return };
    let mut s = shared().lock().unwrap_or_else(|e| e.into_inner());
    s.seen = Some(Instant::now());
    match kind {
        KIND_HELLO_REPLY => s.fl = Some(payload.clone()),
        KIND_RUN_REPLY => s.last_run = Some(payload.clone()),
        _ => {}
    }
    s.replies.push((kind, payload.clone()));
    if s.replies.len() > 32 {
        s.replies.remove(0);
    }
    drop(s);
    if kind == KIND_RUN_REPLY {
        let _ = app.emit("chords-link-result", payload);
    }
}

fn open_ports(app: &tauri::AppHandle) -> Result<Ports> {
    let mut input = midir::MidiInput::new("R9-CLOUD")?;
    input.ignore(midir::Ignore::None); // keep SysEx
    let output = midir::MidiOutput::new("R9-CLOUD")?;
    let handle = app.clone();
    #[cfg(target_os = "macos")]
    {
        use midir::os::unix::{VirtualInput, VirtualOutput};
        let out = output.create_virtual(PORT_NAME).map_err(|e| anyhow::anyhow!("{e}"))?;
        let conn = input
            .create_virtual(PORT_NAME, move |_, message, _| on_message(message, &handle), ())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        return Ok(Ports { out, _input: conn });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let find_out = output
            .ports()
            .into_iter()
            .find(|p| output.port_name(p).is_ok_and(|n| n.contains(PORT_NAME) && !n.contains("Reply")))
            .with_context(|| format!("Create a loopMIDI port named \"{PORT_NAME}\""))?;
        let find_in = input
            .ports()
            .into_iter()
            .find(|p| input.port_name(p).is_ok_and(|n| n.contains(REPLY_PORT_NAME)))
            .with_context(|| format!("Create a loopMIDI port named \"{REPLY_PORT_NAME}\""))?;
        let out = output.connect(&find_out, "r9-out").map_err(|e| anyhow::anyhow!("{e}"))?;
        let conn = input
            .connect(&find_in, "r9-in", move |_, message, _| on_message(message, &handle), ())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(Ports { out, _input: conn })
    }
}

fn ensure_ports(app: &tauri::AppHandle) -> Result<()> {
    let mut s = shared().lock().unwrap_or_else(|e| e.into_inner());
    if s.ports.is_some() {
        return Ok(());
    }
    match open_ports(app) {
        Ok(ports) => {
            s.ports = Some(ports);
            s.port_error = None;
            Ok(())
        }
        Err(error) => {
            s.port_error = Some(error.to_string());
            Err(error)
        }
    }
}

fn send(app: &tauri::AppHandle, kind: u8, payload: &Value) -> Result<()> {
    ensure_ports(app)?;
    let mut s = shared().lock().unwrap_or_else(|e| e.into_inner());
    let ports = s.ports.as_mut().context("MIDI port not open")?;
    ports.out.send(&encode(kind, payload)).map_err(|e| anyhow::anyhow!("{e}"))
}

/// Wait for a reply of `kind` that arrived after `since` (up to `timeout`).
async fn wait_reply(kind: u8, before: usize, timeout: Duration) -> Option<Value> {
    let deadline = Instant::now() + timeout;
    loop {
        {
            let s = shared().lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, value)) = s.replies.iter().skip(before.min(s.replies.len())).find(|(k, _)| *k == kind) {
                return Some(value.clone());
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn reply_count() -> usize {
    shared().lock().map(|s| s.replies.len()).unwrap_or(0)
}

fn settings_path(state: &State) -> PathBuf {
    state.library.config.data_dir.join("chords-link.json")
}

pub fn load_settings(state: &State) -> LinkSettings {
    std::fs::read(settings_path(state))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_settings(state: &State, settings: &LinkSettings) -> Result<()> {
    std::fs::write(settings_path(state), serde_json::to_vec_pretty(settings)?)?;
    Ok(())
}

fn hardware_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    let documents = app.path().document_dir().ok()?;
    Some(documents.join("Image-Line").join("FL Studio").join("Settings").join("Hardware"))
}

fn status(app: &tauri::AppHandle, state: &State) -> LinkStatus {
    let settings = load_settings(state);
    let script = hardware_dir(app).map(|d| d.join(LINK_FOLDER).join(LINK_FILE));
    let current = script.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
    let s = shared().lock().unwrap_or_else(|e| e.into_inner());
    LinkStatus {
        port_ready: s.ports.is_some(),
        port_error: s.port_error.clone(),
        fl: s.fl.clone(),
        seen_ago: s.seen.map(|t| t.elapsed().as_secs_f64()),
        last_run: s.last_run.clone(),
        shortcut: settings.shortcut,
        shortcut_error: s.shortcut_error.clone(),
        script_installed: current.is_some(),
        script_up_to_date: current.as_deref() == Some(LINK_SCRIPT),
    }
}

/// Register (or clear) the system-wide shortcut.
pub fn apply_shortcut(app: &tauri::AppHandle, accelerator: &str) -> Result<()> {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
    let manager = app.global_shortcut();
    manager.unregister_all().ok();
    let result = if accelerator.trim().is_empty() {
        Ok(())
    } else {
        accelerator
            .parse::<Shortcut>()
            .map_err(|e| anyhow::anyhow!("{e}"))
            .and_then(|shortcut| manager.register(shortcut).map_err(|e| anyhow::anyhow!("{e}")))
    };
    shared().lock().unwrap_or_else(|e| e.into_inner()).shortcut_error = result.as_ref().err().map(|e| e.to_string());
    result
}

fn install_link_script(app: &tauri::AppHandle) -> Result<()> {
    let dir = hardware_dir(app).context("Documents folder not found")?;
    anyhow::ensure!(
        dir.parent().is_some_and(|settings| settings.is_dir()),
        "FL Studio settings not found. Open FL Studio once, then try again."
    );
    let target = dir.join(LINK_FOLDER);
    std::fs::create_dir_all(&target)?;
    std::fs::write(target.join(LINK_FILE), LINK_SCRIPT)?;
    Ok(())
}

/// Install or update the Link script without asking, when FL Studio is set up
/// on this computer. With "supportedDevices" in its header, FL picks it for the
/// "R9 Chords" port by itself: nothing to set up in FL.
fn auto_install(app: &tauri::AppHandle) {
    let Some(dir) = hardware_dir(app) else { return };
    if !dir.parent().is_some_and(|settings| settings.is_dir()) {
        return;
    }
    let current = std::fs::read_to_string(dir.join(LINK_FOLDER).join(LINK_FILE)).ok();
    if current.as_deref() != Some(LINK_SCRIPT) {
        match install_link_script(app) {
            Ok(()) => tracing::info!("Installed R9 Chords Link into FL Studio"),
            Err(error) => tracing::warn!(%error, "Could not install R9 Chords Link"),
        }
    }
}

/// Start the link at launch: install the FL scripts, open the ports and
/// register the saved shortcut.
pub fn start(app: &tauri::AppHandle, state: &State) {
    {
        let app = app.clone();
        std::thread::spawn(move || {
            auto_install(&app);
            crate::chords::auto_install_fl_script(&app);
        });
    }
    if let Err(error) = ensure_ports(app) {
        tracing::info!(%error, "R9 Chords Link ports not open yet");
    }
    let settings = load_settings(state);
    if let Err(error) = apply_shortcut(app, &settings.shortcut) {
        tracing::warn!(%error, "Chords shortcut not registered");
    }
}

async fn run_now(app: &tauri::AppHandle, state: &State) -> Result<Value> {
    let settings = load_settings(state);
    let before = reply_count();
    send(app, KIND_RUN, &json!({ "options": settings.options }))?;
    match wait_reply(KIND_RUN_REPLY, before, Duration::from_secs(20)).await {
        Some(reply) => Ok(reply),
        None => bail!("FL Studio did not answer. Check that the R9 Chords Link script is selected in FL's MIDI settings."),
    }
}

/// Called by the global shortcut.
pub fn on_shortcut(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<State>().inner().clone();
        let result = run_now(&app, &state).await.unwrap_or_else(|e| json!({"ok": false, "message": e.to_string()}));
        let _ = app.emit("chords-link-result", result);
    });
}

#[tauri::command]
pub async fn fl_link_status(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<LinkStatus> {
    let _ = ensure_ports(&app);
    Ok(status(&app, &state))
}

/// Ask FL's Link script to introduce itself (what it can do in this FL version).
#[tauri::command]
pub async fn fl_link_ping(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<LinkStatus> {
    let before = reply_count();
    send(&app, KIND_HELLO, &json!({"app": "R9-CLOUD"})).map_err(err)?;
    let _ = wait_reply(KIND_HELLO_REPLY, before, Duration::from_secs(3)).await;
    Ok(status(&app, &state))
}

/// Write chords in FL now (same as the shortcut).
#[tauri::command]
pub async fn fl_link_run(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<Value> {
    run_now(&app, &state).await.map_err(err)
}

#[tauri::command]
pub fn chords_link_settings(state: tauri::State<'_, State>) -> LinkSettings {
    load_settings(&state)
}

#[tauri::command]
pub fn chords_save_link_settings(app: tauri::AppHandle, state: tauri::State<'_, State>, settings: LinkSettings) -> Response<LinkStatus> {
    let previous = load_settings(&state);
    save_settings(&state, &settings).map_err(err)?;
    if previous.shortcut != settings.shortcut {
        apply_shortcut(&app, &settings.shortcut).map_err(err)?;
    }
    Ok(status(&app, &state))
}

/// Install the Link MIDI script into FL Studio's Hardware folder (also done at launch).
#[tauri::command]
pub async fn fl_link_install(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<LinkStatus> {
    let state = state.inner().clone();
    crate::blocking(move || {
        install_link_script(&app)?;
        Ok(status(&app, &state))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysex_round_trip_keeps_every_byte_below_0x80() {
        let payload = json!({"style": "R&B / Neo-Soul", "name": "เบส Pattern", "spice": 0.25});
        let message = encode(KIND_RUN, &payload);
        assert_eq!(&message[..5], &[0xF0, 0x7D, b'R', b'9', KIND_RUN]);
        assert_eq!(*message.last().unwrap(), 0xF7);
        assert!(message[1..message.len() - 1].iter().all(|b| *b < 0x80));
        assert_eq!(decode(&message), Some((KIND_RUN, payload)));
    }

    #[test]
    fn other_sysex_is_ignored() {
        assert_eq!(decode(&[0xF0, 0x43, 0x10, 0xF7]), None);
        assert_eq!(decode(&[0x90, 60, 100]), None);
    }

    #[test]
    fn default_settings_are_the_walking_preset() {
        let settings = LinkSettings::default();
        assert_eq!(settings.shortcut, DEFAULT_SHORTCUT);
        assert_eq!(settings.options["rhythm"], "Follow bass");
        assert_eq!(settings.options["strict_key"], true);
        let parsed: LinkSettings = serde_json::from_str("{\"shortcut\":\"\"}").unwrap();
        assert_eq!(parsed.shortcut, "");
        assert_eq!(parsed.options, LinkSettings::default().options);
    }

    #[test]
    fn shortcut_strings_parse() {
        use tauri_plugin_global_shortcut::Shortcut;
        for accelerator in [DEFAULT_SHORTCUT, "Alt+Shift+C", "CommandOrControl+Alt+J"] {
            assert!(accelerator.parse::<Shortcut>().is_ok(), "{accelerator}");
        }
    }
}
