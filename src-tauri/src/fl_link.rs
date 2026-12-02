//! R9 Chords Link: one key in FL Studio writes chords from the bass pattern
//! into the next pattern, on the chords instrument.
//!
//! FL Studio 2026 runs piano roll scripts and MIDI scripts in separate Pythons,
//! and MIDI scripts cannot run piano roll scripts or edit notes. So the key:
//!   1. tells FL's "R9 Chords Link" MIDI script to focus the piano roll (SysEx),
//!   2. presses FL's own "Run last script again" (Cmd+Option+Y on macOS,
//!      Ctrl+Alt+Y on Windows), which runs "R9 Chords to Next Pattern": it
//!      writes the chords next to the bass with the settings this app saved in
//!      ~/.r9cloud/fl-link/settings.json and drops a request file,
//!   3. the Link script cuts those chords, pastes them into "<bass> Chords" on
//!      the chords instrument, and replies here (SysEx).
//! Pressing keys for the user needs macOS Accessibility permission (asked once).
//!
//! Ports: on macOS the app creates virtual MIDI ports named "R9 Chords"; FL picks
//! the Link script for them by itself (its header names the device). Windows has
//! no virtual ports built in: loopMIDI ports "R9 Chords" and "R9 Chords Reply".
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
pub const DEFAULT_SHORTCUT: &str = "Alt+K";
const LINK_SCRIPT: &str = include_str!("../resources/device_R9ChordsLink.py");
const QUICK_SCRIPT: &str = include_str!("../resources/r9-chords-next-pattern.pyscript");
const QUICK_NAME: &str = "R9 Chords to Next Pattern.pyscript";
const LINK_FOLDER: &str = "R9 Chords Link";
const LINK_FILE: &str = "device_R9ChordsLink.py";

pub const KIND_HELLO: u8 = 0x01;
pub const KIND_HELLO_REPLY: u8 = 0x02;
pub const KIND_RUN_REPLY: u8 = 0x11;
pub const KIND_FOCUS: u8 = 0x12;
pub const KIND_TRACE: u8 = 0x14;
pub const KIND_TRACE_REPLY: u8 = 0x15;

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
    /// FL channel to put the chords on (empty: a chords-like channel, else the one after the bass).
    pub chord_channel: String,
    /// Each key press makes a new pattern ("Bass Chords", "Bass Chords 2", ...);
    /// off: overwrite "Bass Chords".
    pub new_pattern: bool,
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
            chord_channel: String::new(),
            new_pattern: true,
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
    /// macOS: the app may press FL's keys for the user (Accessibility).
    pub can_press_keys: bool,
    pub chord_channel: String,
    pub new_pattern: bool,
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

/// Shared with the FL scripts (they cannot talk to this app directly).
pub fn bridge_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    Some(app.path().home_dir().ok()?.join(".r9cloud").join("fl-link"))
}

const QUICK_PLACEHOLDER: &str = "R9_SETTINGS = None  # R9-CLOUD writes the saved settings here";

fn bridge_body(settings: &LinkSettings) -> Value {
    json!({"options": settings.options, "chord_channel": settings.chord_channel, "color": 5})
}

/// The quick piano roll script with the settings written into it: FL Studio
/// 2026 piano roll scripts cannot write files and may not read them.
pub fn quick_script_for(settings: &LinkSettings) -> String {
    // JSON inside a Python r'''...''' string: a ''' in a value would end it early.
    let json = serde_json::to_string(&bridge_body(settings))
        .unwrap_or_else(|_| "{}".into())
        .replace("'''", "\\u0027\\u0027\\u0027");
    QUICK_SCRIPT.replacen(QUICK_PLACEHOLDER, &format!("R9_SETTINGS = json.loads(r'''{json}''')"), 1)
}

fn install_quick_script(app: &tauri::AppHandle, settings: &LinkSettings) -> Result<()> {
    let Some(scripts) = crate::chords::fl_scripts_dir(app) else { return Ok(()) };
    if !scripts.parent().is_some_and(|s| s.is_dir()) {
        return Ok(()); // FL Studio not set up on this computer
    }
    let path = scripts.join(QUICK_NAME);
    let text = quick_script_for(settings);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&scripts)?;
        std::fs::write(path, text)?;
    }
    Ok(())
}

fn write_bridge_settings(app: &tauri::AppHandle, settings: &LinkSettings) -> Result<()> {
    if let Err(error) = install_quick_script(app, settings) {
        tracing::warn!(%error, "Could not update R9 Chords to Next Pattern");
    }
    let dir = bridge_dir(app).context("Home folder not found")?;
    std::fs::create_dir_all(&dir)?;
    let body = bridge_body(settings);
    let temp = dir.join("settings.tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(&body)?)?;
    std::fs::rename(temp, dir.join("settings.json"))?;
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
        can_press_keys: keys::trusted(false),
        chord_channel: settings.chord_channel,
        new_pattern: settings.new_pattern,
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
    if let Err(error) = write_bridge_settings(app, &settings) {
        tracing::warn!(%error, "Chords settings for FL not written");
    }
    if let Err(error) = apply_shortcut(app, &settings.shortcut) {
        tracing::warn!(%error, "Chords shortcut not registered");
    }
}

/// The one key: focus FL's piano roll, press FL's "Run last script again" and
/// wait for the Link script's report.
async fn trigger(app: &tauri::AppHandle, state: &State, bring_fl_forward: bool) -> Result<Value> {
    if !keys::trusted(false) {
        keys::trusted(true); // shows the macOS permission prompt
        bail!("Allow R9-CLOUD in System Settings > Privacy & Security > Accessibility, then press the key again.");
    }
    let settings = load_settings(state);
    write_bridge_settings(app, &settings)?;
    let before = reply_count();
    // Scripts in FL may not read files: the choices travel with the key press.
    let _ = send(
        app,
        KIND_FOCUS,
        &json!({"chord_channel": settings.chord_channel, "new_pattern": settings.new_pattern}),
    );
    if bring_fl_forward {
        if let Some(path) = crate::chords::fl_studio_path(app) {
            if cfg!(target_os = "macos") {
                let _ = std::process::Command::new("/usr/bin/open").arg("-a").arg(&path).status();
            }
        }
    }
    tokio::time::sleep(Duration::from_millis(if bring_fl_forward { 450 } else { 120 })).await;
    keys::press_rerun(false)?;
    if keys::SECOND_TRY && !fl_saw_change(app, before).await {
        // FL did not react: try the other way macOS may spell Ctrl+Alt+Y.
        tracing::info!("Cmd+Option+Y did nothing in FL, trying Control+Option+Y");
        keys::press_rerun(true)?;
    }
    if let Some(reply) = wait_reply(KIND_RUN_REPLY, before, Duration::from_secs(8)).await {
        return Ok(reply);
    }
    // Ask the Link script what it saw, to say which step failed.
    let asked = reply_count();
    let _ = send(app, KIND_TRACE, &json!({}));
    let trace = wait_reply(KIND_TRACE_REPLY, asked, Duration::from_millis(1500)).await;
    tracing::warn!(?trace, "FL Studio chords did not arrive");
    bail!("{}", explain_timeout(trace.as_ref()))
}

/// Whether FL reported a change (or already finished) shortly after the key press.
async fn fl_saw_change(app: &tauri::AppHandle, before: usize) -> bool {
    tokio::time::sleep(Duration::from_millis(700)).await;
    if wait_reply(KIND_RUN_REPLY, before, Duration::ZERO).await.is_some() {
        return true;
    }
    let asked = reply_count();
    if send(app, KIND_TRACE, &json!({})).is_err() {
        return false;
    }
    let Some(trace) = wait_reply(KIND_TRACE_REPLY, asked, Duration::from_millis(800)).await else { return false };
    trace["trace"].as_array().is_some_and(|lines| lines.iter().any(|l| l.as_str().is_some_and(|l| l.contains("FL changed") || l.contains("start:"))))
}

/// Why no chords arrived, from the Link script's trace (None: it did not answer).
pub fn explain_timeout(trace: Option<&Value>) -> String {
    let rerun = if cfg!(target_os = "macos") { "Cmd+Option+Y and Control+Option+Y" } else { "Ctrl+Alt+Y" };
    let Some(trace) = trace else {
        return "FL Studio did not answer: it is still running the old R9 Chords Link script. Quit FL Studio completely and open it again, then press the key.".into();
    };
    let lines: Vec<&str> = trace["trace"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let has = |word: &str| lines.iter().any(|l| l.contains(word));
    let reason = if !has("key press from R9-CLOUD") {
        "FL Studio did not get the key press signal. Quit FL Studio completely and open it again.".to_string()
    } else if !has("FL changed") {
        format!(
            "R9 pressed {rerun} (FL's Run last script again) but FL repeated another script (if a different script's window opened, close it). FL remembers only the last script it ran: in the bass piano roll choose Tools > Scripts > R9 Chords to Next Pattern once (again after you use any other script), then press the key."
        )
    } else if !has("start:") {
        "The chords were written in the bass piano roll but FL did not report them as a pattern change, so they were not moved.".to_string()
    } else {
        "The chords started moving but did not finish.".to_string()
    };
    if lines.is_empty() {
        reason
    } else {
        format!("{reason} Details: {}", lines.join(" | "))
    }
}


/// Called by the global shortcut.
pub fn on_shortcut(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<State>().inner().clone();
        let result = trigger(&app, &state, false).await.unwrap_or_else(|e| json!({"ok": false, "message": e.to_string()}));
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

/// Write chords in FL now (same as the shortcut; brings FL to the front first).
#[tauri::command]
pub async fn fl_link_run(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<Value> {
    trigger(&app, &state, true).await.map_err(err)
}

/// Pause the system-wide shortcut while the page records a new one (otherwise
/// the current shortcut would swallow the keys being recorded).
#[tauri::command]
pub fn fl_link_pause_shortcut(app: tauri::AppHandle, state: tauri::State<'_, State>, paused: bool) -> Response<()> {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    if paused {
        app.global_shortcut().unregister_all().map_err(err)?;
        Ok(())
    } else {
        apply_shortcut(&app, &load_settings(&state).shortcut).map_err(err)
    }
}

/// Ask macOS for the Accessibility permission (shows the system prompt once).
#[tauri::command]
pub fn fl_link_allow_keys() -> bool {
    keys::trusted(true)
}

#[tauri::command]
pub fn chords_link_settings(state: tauri::State<'_, State>) -> LinkSettings {
    load_settings(&state)
}

#[tauri::command]
pub fn chords_save_link_settings(app: tauri::AppHandle, state: tauri::State<'_, State>, settings: LinkSettings) -> Response<LinkStatus> {
    save_settings(&state, &settings).map_err(err)?;
    write_bridge_settings(&app, &settings).map_err(err)?;
    // Always (re)register: the page may have paused it while recording.
    apply_shortcut(&app, &settings.shortcut).map_err(err)?;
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

/// Pressing FL Studio's "Run last script again" for the user.
#[cfg(target_os = "macos")]
mod keys {
    use core_foundation::{base::TCFType, boolean::CFBoolean, dictionary::CFDictionary, string::CFString};
    use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrustedWithOptions(options: core_foundation::dictionary::CFDictionaryRef) -> bool;
    }

    /// Whether macOS lets this app send key presses (prompt: show the system dialog).
    pub fn trusted(prompt: bool) -> bool {
        let key = CFString::new("AXTrustedCheckOptionPrompt");
        let options = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::from(prompt).as_CFType())]);
        unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) }
    }

    /// FL's "Run last script again" is stored as Ctrl+Alt+Y. On macOS FL may
    /// read it as Cmd+Option+Y (`second` = false) or Control+Option+Y (true).
    /// The modifiers are pressed as real keys: FL checks the keyboard state,
    /// not only the flags on the Y event.
    pub fn press_rerun(second: bool) -> anyhow::Result<()> {
        const KEY_Y: u16 = 16; // kVK_ANSI_Y
        const KEY_COMMAND: u16 = 55;
        const KEY_OPTION: u16 = 58;
        const KEY_CONTROL: u16 = 59;
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .map_err(|_| anyhow::anyhow!("Could not create a keyboard event source"))?;
        let (first_key, first_flag) = if second {
            (KEY_CONTROL, CGEventFlags::CGEventFlagControl)
        } else {
            (KEY_COMMAND, CGEventFlags::CGEventFlagCommand)
        };
        let both = first_flag | CGEventFlags::CGEventFlagAlternate;
        let post = |key: u16, down: bool, flags: CGEventFlags| -> anyhow::Result<()> {
            let event = CGEvent::new_keyboard_event(source.clone(), key, down)
                .map_err(|_| anyhow::anyhow!("Could not create a key press"))?;
            event.set_flags(flags);
            event.post(CGEventTapLocation::HID);
            std::thread::sleep(std::time::Duration::from_millis(12));
            Ok(())
        };
        post(first_key, true, first_flag)?;
        post(KEY_OPTION, true, both)?;
        post(KEY_Y, true, both)?;
        post(KEY_Y, false, both)?;
        post(KEY_OPTION, false, first_flag)?;
        post(first_key, false, CGEventFlags::CGEventFlagNull)?;
        Ok(())
    }

    /// Whether there is another key combination to try.
    pub const SECOND_TRY: bool = true;
}

#[cfg(target_os = "windows")]
mod keys {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_CONTROL, VK_MENU,
    };

    pub fn trusted(_prompt: bool) -> bool {
        true
    }

    fn key(vk: u16, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 },
            },
        }
    }

    pub const SECOND_TRY: bool = false;

    /// FL Studio's "Run last script again": Ctrl+Alt+Y.
    pub fn press_rerun(_second: bool) -> anyhow::Result<()> {
        let y = b'Y' as u16;
        let inputs = [
            key(VK_CONTROL, false),
            key(VK_MENU, false),
            key(y, false),
            key(y, true),
            key(VK_MENU, true),
            key(VK_CONTROL, true),
        ];
        let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        anyhow::ensure!(sent as usize == inputs.len(), "Windows did not accept the key presses");
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod keys {
    pub fn trusted(_prompt: bool) -> bool {
        false
    }
    pub const SECOND_TRY: bool = false;
    pub fn press_rerun(_second: bool) -> anyhow::Result<()> {
        anyhow::bail!("Not supported on this system")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysex_round_trip_keeps_every_byte_below_0x80() {
        let payload = json!({"style": "R&B / Neo-Soul", "name": "เบส Pattern", "spice": 0.25});
        let message = encode(KIND_FOCUS, &payload);
        assert_eq!(&message[..5], &[0xF0, 0x7D, b'R', b'9', KIND_FOCUS]);
        assert_eq!(*message.last().unwrap(), 0xF7);
        assert!(message[1..message.len() - 1].iter().all(|b| *b < 0x80));
        assert_eq!(decode(&message), Some((KIND_FOCUS, payload)));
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
    fn settings_are_written_into_the_quick_script() {
        assert!(QUICK_SCRIPT.contains(QUICK_PLACEHOLDER), "the quick script lost its settings line");
        let mut settings = LinkSettings::default();
        settings.chord_channel = "Serum '''Pad\" 2".into();
        let script = quick_script_for(&settings);
        assert!(!script.contains(QUICK_PLACEHOLDER));
        let line = script.lines().find(|l| l.starts_with("R9_SETTINGS = json.loads(r'''")).expect("settings line");
        let body = line.trim_start_matches("R9_SETTINGS = json.loads(r'''").trim_end_matches("''')");
        assert!(!body.contains("'''"));
        let parsed: Value = serde_json::from_str(body).expect("valid JSON inside the raw string");
        assert_eq!(parsed["chord_channel"], "Serum '''Pad\" 2");
        assert_eq!(parsed["options"]["rhythm"], "Follow bass");
    }

    #[test]
    fn timeouts_say_which_step_failed() {
        assert!(explain_timeout(None).contains("old R9 Chords Link"));
        let only_key = json!({"trace": ["1.00 key press from R9-CLOUD {}"]});
        let text = explain_timeout(Some(&only_key));
        assert!(text.contains("repeated another script") && text.contains("Details: 1.00 key press"), "{text}");
        let changed = json!({"trace": ["1 key press from R9-CLOUD {}", "2 FL changed flags=4"]});
        assert!(explain_timeout(Some(&changed)).contains("did not report them as a pattern change"));
        let started = json!({"trace": ["1 key press from R9-CLOUD {}", "2 FL changed flags=1024", "3 start: pattern 'Bass'"]});
        assert!(explain_timeout(Some(&started)).contains("did not finish"));
    }

    #[test]
    fn shortcut_strings_parse() {
        use tauri_plugin_global_shortcut::Shortcut;
        for accelerator in [DEFAULT_SHORTCUT, "Alt+K", "Alt+Shift+C", "CommandOrControl+Alt+J", "Alt+Backquote", "Alt+E", "Alt+Minus", "Alt+F5", "Alt+Digit1", "Alt+1", "CommandOrControl+Shift+9"] {
            assert!(accelerator.parse::<Shortcut>().is_ok(), "{accelerator}");
        }
    }
}
