//! R9 Chords Link: one key writes chords from the bass pattern in FL Studio
//! into the next pattern, on the chords instrument. Nothing to set up in FL.
//!
//! FL Studio 2026 runs piano roll scripts and MIDI scripts in separate Pythons;
//! MIDI scripts cannot edit notes or run piano roll scripts directly. So:
//!   1. the shortcut sends RUN (SysEx) to FL's "R9 Chords Link" MIDI script,
//!      with the chords instrument and pattern mode,
//!   2. the Link script opens the piano roll's Tools menu and picks the last
//!      script, "R9 Chords to Next Pattern" (named to sort last; this app
//!      checks that no other script sorts after it). That piano roll script
//!      writes the chords next to the bass with the settings this app wrote
//!      into it,
//!   3. the Link script cuts those chords, pastes them into "<bass> Chords" on
//!      the chords instrument, and replies here (SysEx).
//!
//! No key presses are simulated, so no macOS Accessibility permission.
//!
//! Ports: on macOS the app creates virtual MIDI ports named "R9 Chords"; FL picks
//! the Link script for them (its header names the device; `fl_devices` keeps
//! FL's device entry enabled). Windows has no virtual ports built in: loopMIDI
//! ports "R9 Chords" and "R9 Chords Reply".
//!
//! SysEx: F0 7D 'R' '9' <kind> <JSON, ASCII> F7 (0x7D = non-commercial ID).

use crate::{err, Response, State};
use anyhow::{bail, ensure, Context, Result};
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
/// Sorts after every script FL ships, so Up in the Tools menu selects it.
const QUICK_NAME: &str = if cfg!(target_os = "windows") { WINDOWS_QUICK_NAME } else { NOTE_QUICK_NAME };
/// FL on a Mac sorts by character code, so a symbol comes last there.
const NOTE_QUICK_NAME: &str = "\u{266b} R9 Chords to Next Pattern.pyscript";
/// FL on Windows sorts the way Explorer does: symbols come first, so the note
/// name was the first script and the key ran someone else's last one.
const WINDOWS_QUICK_NAME: &str = "zzz R9 Chords to Next Pattern.pyscript";
/// Earlier name, removed when installing.
const OLD_QUICK_NAME: &str = "R9 Chords to Next Pattern.pyscript";
const LINK_FOLDER: &str = "R9 Chords Link";
const LINK_FILE: &str = "device_R9ChordsLink.py";

pub const KIND_HELLO: u8 = 0x01;
pub const KIND_HELLO_REPLY: u8 = 0x02;
pub const KIND_RUN_REPLY: u8 = 0x11;
pub const KIND_RUN: u8 = 0x12;
pub const KIND_TRACE: u8 = 0x14;
pub const KIND_TRACE_REPLY: u8 = 0x15;
pub const KIND_IMPORT: u8 = 0x16;
/// Unasked, from FL: its tempo or open project changed.
pub const KIND_TEMPO: u8 = 0x17;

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

/// Puts SysEx messages back together. Windows hands a message over in pieces of
/// at most 1024 bytes, and FL's answer names every channel of the project, so a
/// real project's answer is longer than that.
#[derive(Default)]
struct Assembler(Vec<u8>);

impl Assembler {
    /// Far above any answer; a message that never ends is dropped.
    const MAX: usize = 1 << 20;

    /// The whole message, once its last piece is in.
    fn push(&mut self, piece: &[u8]) -> Option<Vec<u8>> {
        match piece.first()? {
            0xF0 => self.0.clear(),
            // Another MIDI message, or the rest of one whose start was missed.
            first if self.0.is_empty() || (*first >= 0x80 && *first != 0xF7) => return None,
            _ => {}
        }
        self.0.extend_from_slice(piece);
        if self.0.last() == Some(&0xF7) {
            return Some(std::mem::take(&mut self.0));
        }
        if self.0.len() > Self::MAX {
            self.0.clear();
        }
        None
    }
}

/// What FL's script sends. The app also hears its own messages on Windows,
/// where a cable carries both directions.
fn from_fl(kind: u8) -> bool {
    matches!(kind, KIND_HELLO_REPLY | KIND_RUN_REPLY | KIND_TRACE_REPLY | KIND_TEMPO)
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
}

impl Default for LinkSettings {
    fn default() -> Self {
        Self {
            shortcut: DEFAULT_SHORTCUT.into(),
            options: json!({
                "style": "Basic",
                "spice": 0.0,
                "strict_key": true,
                "rhythm": "Sam Cha",
                "change": "auto",
            }),
            chord_channel: String::new(),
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
    /// Why the Link script would not run the chords script (another script
    /// sorts after it in FL's Scripts menu), if so.
    pub menu_problem: Option<String>,
    pub chord_channel: String,
    /// FL Studio has been opened on this computer (its settings folder exists).
    pub fl_found: bool,
    /// Windows needs loopMIDI for the app's ports; true when they are missing there.
    pub needs_loop_midi: bool,
}

struct Ports {
    out: midir::MidiOutputConnection,
    _inputs: Vec<midir::MidiInputConnection<Assembler>>,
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
    /// How many answers came in all; `replies` holds the last of them.
    received: usize,
    /// The last answer and its time: the same one can arrive on both cables.
    last: Option<(Vec<u8>, Instant)>,
}

fn shared() -> &'static Arc<Mutex<Shared>> {
    static SHARED: OnceLock<Arc<Mutex<Shared>>> = OnceLock::new();
    SHARED.get_or_init(Default::default)
}

impl Shared {
    fn is_repeat(&mut self, message: &[u8]) -> bool {
        let now = Instant::now();
        let repeat = self.last.as_ref().is_some_and(|(last, at)| last == message && now.duration_since(*at) < Duration::from_millis(300));
        self.last = Some((message.to_vec(), now));
        repeat
    }

    fn keep(&mut self, kind: u8, payload: Value) {
        self.received += 1;
        self.replies.push((kind, payload));
        if self.replies.len() > 32 {
            self.replies.remove(0);
        }
    }

    /// The first answer of `kind` after the `before` first ones.
    fn answer(&self, kind: u8, before: usize) -> Option<&Value> {
        let dropped = self.received - self.replies.len();
        self.replies.iter().skip(before.saturating_sub(dropped)).find(|(k, _)| *k == kind).map(|(_, value)| value)
    }
}

fn on_piece(piece: &[u8], assembler: &mut Assembler, app: &tauri::AppHandle) {
    if let Some(message) = assembler.push(piece) {
        on_message(&message, app);
    }
}

fn on_message(message: &[u8], app: &tauri::AppHandle) {
    let Some((kind, payload)) = decode(message).filter(|(kind, _)| from_fl(*kind)) else { return };
    if let Some(now) = crate::project_match::tempo_now(&payload) {
        let _ = app.emit("fl-tempo", now);
    }
    let mut s = shared().lock().unwrap_or_else(|e| e.into_inner());
    if kind == KIND_TEMPO {
        // Not an answer: it must not push the ones being waited for out.
        s.seen = Some(Instant::now());
        return;
    }
    if s.is_repeat(message) {
        return;
    }
    s.seen = Some(Instant::now());
    match kind {
        KIND_HELLO_REPLY => s.fl = Some(payload.clone()),
        KIND_RUN_REPLY => s.last_run = Some(payload.clone()),
        _ => {}
    }
    s.keep(kind, payload.clone());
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
            .create_virtual(PORT_NAME, move |_, piece, assembler| on_piece(piece, assembler, &handle), Assembler::default())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        return Ok(Ports { out, _inputs: vec![conn] });
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Which MIDI ports exist right now — so a log shows whether loopMIDI or
        // Windows MIDI Services actually created "R9 Chords"/"R9 Chords Reply".
        let out_names: Vec<String> = output.ports().iter().filter_map(|p| output.port_name(p).ok()).collect();
        let in_names: Vec<String> = input.ports().iter().filter_map(|p| input.port_name(p).ok()).collect();
        tracing::info!(outputs = ?out_names, inputs = ?in_names, want_out = PORT_NAME, want_in = REPLY_PORT_NAME, "MIDI ports present");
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
            .connect(&find_in, "r9-in", move |_, piece, assembler| on_piece(piece, assembler, &handle), Assembler::default())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let mut inputs = vec![conn];
        // FL answers on its output with the script's port number. It gives that
        // number to its "R9 Chords" output again each time it opens (seen with
        // FL Studio 2026), and then the answer comes back on that cable: listen
        // there too.
        match listen_on_command_cable(app) {
            Ok(conn) => inputs.push(conn),
            Err(error) => tracing::info!(%error, "Listening for FL Studio on the reply port only"),
        }
        Ok(Ports { out, _inputs: inputs })
    }
}

#[cfg(not(target_os = "macos"))]
fn listen_on_command_cable(app: &tauri::AppHandle) -> Result<midir::MidiInputConnection<Assembler>> {
    let mut input = midir::MidiInput::new("R9-CLOUD")?;
    input.ignore(midir::Ignore::None); // keep SysEx
    let port = input
        .ports()
        .into_iter()
        .find(|p| input.port_name(p).is_ok_and(|n| n.contains(PORT_NAME) && !n.contains("Reply")))
        .context("no such input")?;
    let handle = app.clone();
    input
        .connect(&port, "r9-in-2", move |_, piece, assembler| on_piece(piece, assembler, &handle), Assembler::default())
        .map_err(|e| anyhow::anyhow!("{e}"))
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
            tracing::info!("MIDI ports connected (R9 Chords ready)");
            Ok(())
        }
        Err(error) => {
            tracing::info!(error = %error, "MIDI ports not ready");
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
            if let Some(value) = s.answer(kind, before) {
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
    shared().lock().map(|s| s.received).unwrap_or(0)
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

/// `armed_until` (Unix seconds): the chords script only swaps the bass for the
/// chords until then, so running it by hand from FL's menu changes nothing.
fn bridge_body(settings: &LinkSettings, armed_until: u64) -> Value {
    json!({"options": settings.options, "chord_channel": settings.chord_channel, "color": 5, "armed_until": armed_until})
}

/// The quick piano roll script with the settings written into it: FL Studio
/// 2026 piano roll scripts cannot write files and may not read them.
pub fn quick_script_for(settings: &LinkSettings, armed_until: u64) -> String {
    script_with(bridge_body(settings, armed_until))
}

fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

fn script_with(body: Value) -> String {
    // JSON inside a Python r'''...''' string: a ''' in a value would end it early.
    let json = serde_json::to_string(&body)
        .unwrap_or_else(|_| "{}".into())
        .replace("'''", "\\u0027\\u0027\\u0027");
    // Plain ASCII, whatever the names in it: on Windows the file may be read in
    // the computer's own code page (874 in Thai), where other bytes are invalid.
    let json = ascii_json(&json);
    QUICK_SCRIPT.replacen(QUICK_PLACEHOLDER, &format!("R9_SETTINGS = json.loads(r'''{json}''')"), 1)
}

fn install_quick_script(app: &tauri::AppHandle, settings: &LinkSettings, armed_until: u64) -> Result<()> {
    install_script_text(app, quick_script_for(settings, armed_until))
}

fn install_script_text(app: &tauri::AppHandle, text: String) -> Result<()> {
    let Some(scripts) = crate::chords::fl_scripts_dir(app) else { return Ok(()) };
    if !scripts.parent().is_some_and(|s| s.is_dir()) {
        return Ok(()); // FL Studio not set up on this computer
    }
    for old in [OLD_QUICK_NAME, NOTE_QUICK_NAME, WINDOWS_QUICK_NAME] {
        if old != QUICK_NAME {
            let _ = std::fs::remove_file(scripts.join(old));
        }
    }
    let path = scripts.join(QUICK_NAME);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(&scripts)?;
        std::fs::write(path, text)?;
    }
    Ok(())
}

fn write_bridge_settings(app: &tauri::AppHandle, settings: &LinkSettings, armed_until: u64) -> Result<()> {
    if fl_files_open() {
        if let Err(error) = install_quick_script(app, settings, armed_until) {
            tracing::warn!(%error, "Could not update R9 Chords to Next Pattern");
        }
    }
    let dir = bridge_dir(app).context("Home folder not found")?;
    std::fs::create_dir_all(&dir)?;
    let body = bridge_body(settings, 0);
    let temp = dir.join("settings.tmp");
    std::fs::write(&temp, serde_json::to_vec_pretty(&body)?)?;
    std::fs::rename(temp, dir.join("settings.json"))?;
    Ok(())
}

/// FL's own piano roll scripts folder.
fn system_scripts_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    let fl = crate::chords::fl_studio_path(app)?;
    let base = if cfg!(target_os = "macos") { fl.join("Contents/Resources/FL") } else { fl.parent()?.to_path_buf() };
    Some(base.join("System").join("Config").join("Piano roll scripts"))
}

fn script_names(dir: &std::path::Path, out: &mut Vec<String>, depth: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth < 4 {
            script_names(&path, out, depth + 1);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pyscript")) {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                out.push(stem.to_string());
            }
        }
    }
}

/// FL lists every script (all folders together) sorted by name, ignoring case.
/// The Link script picks the last one, so nothing may sort after ours.
pub fn scripts_after_ours(names: &[String]) -> Vec<String> {
    after_ours(names, cfg!(target_os = "windows"))
}

fn after_ours(names: &[String], windows: bool) -> Vec<String> {
    let ours = if windows { WINDOWS_QUICK_NAME } else { NOTE_QUICK_NAME };
    // Windows puts names that start with a symbol before every letter.
    let key = |name: &str| (!windows || name.starts_with(char::is_alphabetic), name.to_lowercase());
    let ours = key(ours.trim_end_matches(".pyscript"));
    let mut after: Vec<String> = names.iter().filter(|n| key(n) > ours).cloned().collect();
    after.sort();
    after.dedup();
    after
}

fn menu_problem(app: &tauri::AppHandle) -> Option<String> {
    let mut names = Vec::new();
    if let Some(dir) = crate::chords::fl_scripts_dir(app) {
        script_names(&dir, &mut names, 0);
    }
    if let Some(dir) = system_scripts_dir(app) {
        script_names(&dir, &mut names, 0);
    }
    let after = scripts_after_ours(&names);
    let first = after.first()?;
    Some(format!(
        "The piano roll script \"{first}\" comes after R9's in FL's Scripts menu. Rename it so it comes earlier in the alphabet, then press the key again."
    ))
}

fn hardware_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    crate::chords::fl_settings_dir(app).map(|settings| settings.join("Hardware"))
}

/// Whether the link may read and write FL's folder. On macOS it is inside
/// Documents, which the system asks the user about, and asks again after every
/// update because the app is not signed with an Apple ID. So nothing there is
/// touched at launch: only once the user uses the link (see `use_fl_files`).
static FL_FILES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(cfg!(not(target_os = "macos")));

pub(crate) fn fl_files_open() -> bool {
    FL_FILES.load(std::sync::atomic::Ordering::Relaxed)
}

/// The user is using the link now: from here on FL's folder may be read and
/// written. The first time, the scripts in FL are brought up to date.
pub(crate) fn use_fl_files(app: &tauri::AppHandle) {
    if !FL_FILES.swap(true, std::sync::atomic::Ordering::Relaxed) {
        auto_install(app);
        crate::chords::remove_old_fl_script(app);
    }
}

/// A copy of the Link script last put in FL, kept in the app's own folder so its
/// state is known without opening FL's.
fn installed_copy(app: &tauri::AppHandle) -> PathBuf {
    app.state::<State>().library.config.data_dir.join("fl-link-installed.py")
}

pub(crate) fn status(app: &tauri::AppHandle, state: &State) -> LinkStatus {
    let settings = load_settings(state);
    let open = fl_files_open();
    let script = if open { hardware_dir(app).map(|d| d.join(LINK_FOLDER).join(LINK_FILE)) } else { Some(installed_copy(app)) };
    let current = script.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
    let s = shared().lock().unwrap_or_else(|e| e.into_inner());
    let out = LinkStatus {
        port_ready: s.ports.is_some(),
        port_error: s.port_error.clone(),
        fl: s.fl.clone(),
        seen_ago: s.seen.map(|t| t.elapsed().as_secs_f64()),
        last_run: s.last_run.clone(),
        shortcut: settings.shortcut,
        shortcut_error: s.shortcut_error.clone(),
        script_installed: current.is_some(),
        script_up_to_date: current.as_deref() == Some(LINK_SCRIPT),
        menu_problem: if open { menu_problem(app) } else { None },
        chord_channel: settings.chord_channel,
        fl_found: if open { fl_found(app) } else { crate::chords::fl_studio_path(app).is_some() },
        needs_loop_midi: cfg!(not(target_os = "macos")) && s.ports.is_none(),
    };
    drop(s);
    // One line that says, in plain terms, exactly where the link stands — logged
    // only when it changes, so a status poll does not flood the file. Read this
    // first when diagnosing "FL not found": it names the failing stage.
    let snap = format!(
        "port_ready={} port_error={:?} fl_replying={} seen_ago={:?}s script_installed={} script_up_to_date={} fl_found={} needs_loop_midi={}",
        out.port_ready,
        out.port_error,
        out.fl.is_some(),
        out.seen_ago.map(|s| s.round() as i64),
        out.script_installed,
        out.script_up_to_date,
        out.fl_found,
        out.needs_loop_midi,
    );
    {
        static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if *last != snap {
            tracing::info!(status = %snap, "FL link status");
            *last = snap;
        }
    }
    out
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

fn fl_found(app: &tauri::AppHandle) -> bool {
    if crate::chords::fl_user_data(app).is_some() {
        return true;
    }
    // Windows: FL registers itself even before it has written MIDI devices or
    // created its user folder (e.g. a fresh FL 2024/2025 install); and a running
    // FL is proof it is here, wherever it was installed.
    #[cfg(target_os = "windows")]
    {
        let installed = crate::fl_windows::fl_installed();
        let running = crate::fl_windows::fl_running();
        tracing::info!(installed, running, "FL Studio detection (Windows)");
        if installed || running {
            return true;
        }
    }
    false
}

fn install_link_script(app: &tauri::AppHandle) -> Result<()> {
    // Found = FL's settings exist, or FL is installed and was never opened
    // (FL reads the Hardware folder we create here on its first start).
    let dir = hardware_dir(app).context("FL Studio was not found on this computer.")?;
    let target = dir.join(LINK_FOLDER);
    std::fs::create_dir_all(&target)?;
    std::fs::write(target.join(LINK_FILE), LINK_SCRIPT)?;
    let _ = std::fs::write(installed_copy(app), LINK_SCRIPT);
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
    } else {
        let _ = std::fs::write(installed_copy(app), LINK_SCRIPT);
    }
}

/// FL's MIDI settings as they were before R9 changed them.
#[cfg(target_os = "windows")]
fn fl_backups(state: &State) -> PathBuf {
    state.library.config.data_dir.join("FL Studio backups")
}

/// Start the link at launch: install the FL scripts (not on macOS, where that
/// waits for `use_fl_files`), open the ports and register the saved shortcut.
pub fn start(app: &tauri::AppHandle, state: &State) {
    {
        let app = app.clone();
        if fl_files_open() {
            std::thread::spawn(move || {
                auto_install(&app);
                crate::chords::remove_old_fl_script(&app);
            });
        }
        crate::fl_devices::watch();
        #[cfg(target_os = "windows")]
        crate::fl_windows::watch(fl_backups(state));
    }
    if let Err(error) = ensure_ports(app) {
        tracing::info!(%error, "R9 Chords Link ports not open yet");
    }
    let settings = load_settings(state);
    if let Err(error) = write_bridge_settings(app, &settings, 0) {
        tracing::warn!(%error, "Chords settings for FL not written");
    }
    if let Err(error) = apply_shortcut(app, &settings.shortcut) {
        tracing::warn!(%error, "Chords shortcut not registered");
    }
}

/// The one key: ask FL's Link script to run the chords script in the focused
/// piano roll and move the chords, then wait for its report.
async fn trigger(app: &tauri::AppHandle, state: &State, bring_fl_forward: bool) -> Result<Value> {
    use_fl_files(app);
    let settings = load_settings(state);
    // The chords script carries the settings, armed for this key press.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    write_bridge_settings(app, &settings, now + 30)?;
    let problem = menu_problem(app);
    if bring_fl_forward {
        bring_fl_to_front(app).await;
    }
    let before = reply_count();
    send(
        app,
        KIND_RUN,
        &json!({
            "chord_channel": settings.chord_channel,
            "menu_ok": problem.is_none(),
            "menu_problem": problem,
        }),
    )?;
    if let Some(reply) = wait_reply(KIND_RUN_REPLY, before, Duration::from_secs(14)).await {
        if reply["ok"] != true {
            keep_trace(app, state, "key", &reply).await;
        }
        return Ok(reply);
    }
    // Ask the Link script what it saw, to say which step failed.
    let trace = keep_trace(app, state, "key", &json!({"ok": false, "message": "no answer from FL"})).await;
    bail!("{}", explain_timeout(trace.as_ref()))
}

/// When FL says it failed, keep what its Link script saw (the steps, FL's
/// focus and menus) in the log, to tell why.
async fn keep_trace(app: &tauri::AppHandle, state: &State, what: &str, reply: &Value) -> Option<Value> {
    let asked = reply_count();
    let _ = send(app, KIND_TRACE, &json!({}));
    let trace = wait_reply(KIND_TRACE_REPLY, asked, Duration::from_millis(1500)).await;
    tracing::warn!(?trace, ?reply, "FL Studio {what} failed");
    // Earlier versions kept this in a file.
    let _ = std::fs::remove_file(state.library.config.data_dir.join("logs").join("fl-link-last.json"));
    trace
}

/// Bring FL Studio to the front and wait until the system says it is there (keys
/// and menus only reach the front app). Up to 3 s, then go on anyway.
async fn bring_fl_to_front(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let Some(path) = crate::chords::fl_studio_path(app) else { return };
        let _ = std::process::Command::new("/usr/bin/open").arg("-a").arg(&path).status();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    #[cfg(target_os = "windows")]
    if !fl_is_front() && !crate::fl_process::bring_fl_forward() {
        tracing::warn!("Windows did not bring FL Studio to the front");
        return;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return;
    #[allow(unreachable_code)]
    for _ in 0..30 {
        if fl_is_front() {
            tokio::time::sleep(Duration::from_millis(150)).await; // its windows settle
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tracing::warn!("FL Studio did not come to the front");
}

#[cfg(target_os = "windows")]
fn fl_is_front() -> bool {
    crate::fl_process::fl_is_front()
}

#[cfg(not(target_os = "windows"))]
fn fl_is_front() -> bool {
    let run = |args: &[&str]| {
        std::process::Command::new("/usr/bin/lsappinfo")
            .args(args)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    let front = run(&["front"]);
    let front = front.trim();
    !front.is_empty() && run(&["info", "-only", "name", front]).contains("FL Studio")
}

/// Why no chords arrived, from the Link script's trace (None: it did not answer).
pub fn explain_timeout(trace: Option<&Value>) -> String {
    let Some(trace) = trace else {
        return "FL Studio did not answer. Quit FL Studio completely and open it again (R9-CLOUD set it up), then press the key.".into();
    };
    if trace["mode"] != "menu" {
        return "FL Studio still runs the previous R9 Chords Link script. Quit FL Studio completely and open it again, then press the key.".into();
    }
    let lines: Vec<&str> = trace["trace"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let has = |word: &str| lines.iter().any(|l| l.contains(word));
    let reason = if !has("key press from R9-CLOUD") {
        "FL Studio did not get the key press. Quit FL Studio completely and open it again.".to_string()
    } else if !has("tools menu") {
        "FL Studio was busy. Press the key again.".to_string()
    } else if !has("FL changed") {
        "The chords script did not run in the piano roll. Click the bass piano roll, then press the key again.".to_string()
    } else {
        "The chords were written but not moved to the next pattern.".to_string()
    };
    if lines.is_empty() {
        reason
    } else {
        format!("{reason} Details: {}", lines.join(" | "))
    }
}

/// What the chord chart sends to FL: chords with times in beats from the
/// pattern's start, `[start, end, root, quality, bass]`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ImportRequest {
    pub name: String,
    pub chords: Vec<(f64, f64, Option<u8>, Option<String>, Option<u8>)>,
    pub bass: bool,
    #[serde(default)]
    pub bass_channel: Option<String>,
    #[serde(default)]
    pub tempo: Option<f64>,
    /// The song's own notes, [start, length, pitch, velocity] in beats: FL
    /// writes these instead of voicing the chords (and the bass line).
    #[serde(default)]
    pub notes: Vec<(f64, f64, u8, f32)>,
    #[serde(default)]
    pub bass_notes: Vec<(f64, f64, u8, f32)>,
}

/// The chords script's settings for an import: the saved options plus the
/// chart, armed for this request.
pub fn import_body(settings: &LinkSettings, request: &ImportRequest, armed_until: u64) -> Value {
    let mut body = bridge_body(settings, armed_until);
    body["import"] = json!({"chords": request.chords, "bass": request.bass,
        "notes": request.notes, "bass_notes": request.bass_notes});
    body
}

/// Put a song's chord chart into a new FL pattern (chords, and their bass).
async fn import(app: &tauri::AppHandle, state: &State, request: &ImportRequest) -> Result<Value> {
    ensure!(!request.chords.is_empty(), "No chords to put in FL");
    let settings = load_settings(state);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    install_script_text(app, script_with(import_body(&settings, request, now + 30)))?;
    let problem = menu_problem(app);
    bring_fl_to_front(app).await;
    let before = reply_count();
    let sent = send(
        app,
        KIND_IMPORT,
        &json!({
            "chord_channel": settings.chord_channel,
            "menu_ok": problem.is_none(),
            "menu_problem": problem,
            "bass": request.bass,
            "bass_channel": request.bass_channel,
            "name": request.name,
            "tempo": request.tempo,
        }),
    );
    let reply = match sent {
        Ok(()) => wait_reply(KIND_RUN_REPLY, before, Duration::from_secs(20)).await,
        Err(_) => None,
    };
    // Back to the bass-to-chords settings, unarmed, whatever happened.
    if let Err(error) = write_bridge_settings(app, &settings, 0) {
        tracing::warn!(%error, "Chords settings for FL not restored");
    }
    sent?;
    if let Some(reply) = reply {
        if reply["ok"] != true {
            keep_trace(app, state, "import", &reply).await;
        }
        return Ok(reply);
    }
    let trace = keep_trace(app, state, "import", &json!({"ok": false, "message": "no answer from FL"})).await;
    bail!("{}", explain_timeout(trace.as_ref()))
}

#[tauri::command]
pub async fn fl_link_import(
    app: tauri::AppHandle,
    state: tauri::State<'_, State>,
    request: ImportRequest,
) -> Response<Value> {
    use_fl_files(&app);
    import(&app, &state, &request).await.map_err(err)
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

/// Install or update the Link script in FL Studio now (the readiness check's button).
#[tauri::command]
pub async fn fl_link_install(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<LinkStatus> {
    use_fl_files(&app);
    install_link_script(&app).map_err(err)?;
    let _ = ensure_ports(&app);
    Ok(status(&app, &state))
}

/// Windows: set the whole link up with one click. On Windows 11 25H2+ it makes
/// the "R9 Chords" ports as native Windows MIDI Services loopbacks (no install);
/// otherwise, or if those ports do not appear, it installs loopMIDI (official,
/// signature-checked) when missing, adds the ports, and starts it. Either way it
/// then sets FL's MIDI devices while FL is closed. Elsewhere it only reports status.
#[tauri::command]
pub async fn fl_link_setup(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<LinkStatus> {
    #[cfg(target_os = "windows")]
    {
        let step = |name: &str| {
            let _ = app.emit("fl-setup-progress", json!({ "step": name }));
        };
        tracing::info!("FL link setup started (Windows)");
        if ensure_ports(&app).is_err() {
            // Prefer the native Windows MIDI Services loopback (Win11 25H2+): no
            // third-party driver, and the port names are the same as loopMIDI's.
            let mut ready = false;
            let have_midi_services =
                tauri::async_runtime::spawn_blocking(crate::fl_windows::midi_services_available)
                    .await
                    .unwrap_or(false);
            tracing::info!(have_midi_services, "setup: MIDI Services availability");
            if have_midi_services {
                step("midi-services");
                let made = tauri::async_runtime::spawn_blocking(crate::fl_windows::configure_midi_services)
                    .await
                    .map_err(err)?
                    .unwrap_or(false);
                tracing::info!(made, "setup: configured MIDI Services loopback");
                if made {
                    let since = Instant::now();
                    while ensure_ports(&app).is_err() && since.elapsed() < Duration::from_secs(15) {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                    ready = ensure_ports(&app).is_ok();
                }
            }
            // Fall back to loopMIDI when MIDI Services is absent or its ports did
            // not appear.
            tracing::info!(ready_via_midi_services = ready, "setup: falling back to loopMIDI?");
            if !ready {
                let have_loopmidi = crate::fl_windows::loopmidi_exe().is_some();
                tracing::info!(have_loopmidi, "setup: loopMIDI present before install");
                let exe = match crate::fl_windows::loopmidi_exe() {
                    Some(exe) => exe,
                    None => {
                        step("installing");
                        let work = std::env::temp_dir().join(format!("r9-loopmidi-{}", std::process::id()));
                        let result = crate::fl_windows::install_loopmidi(&work).await;
                        let _ = std::fs::remove_dir_all(&work);
                        result.map_err(err)?;
                        crate::fl_windows::loopmidi_exe().ok_or("loopMIDI was not installed")?
                    }
                };
                step("ports");
                tauri::async_runtime::spawn_blocking(move || crate::fl_windows::configure_loopmidi(&exe))
                    .await
                    .map_err(err)?
                    .map_err(err)?;
                let since = Instant::now();
                while ensure_ports(&app).is_err() && since.elapsed() < Duration::from_secs(20) {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }
        }
        step("fl");
        let backups = fl_backups(&state);
        let _ = tauri::async_runtime::spawn_blocking(move || crate::fl_windows::configure_fl(&backups)).await;
        let script = install_link_script(&app);
        tracing::info!(script_ok = script.is_ok(), "setup: installed Link script");
    }
    let _ = ensure_ports(&app);
    let out = status(&app, &state);
    tracing::info!(port_ready = out.port_ready, fl_found = out.fl_found, needs_loop_midi = out.needs_loop_midi, "FL link setup finished");
    Ok(out)
}

#[tauri::command]
pub async fn fl_link_status(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<LinkStatus> {
    let _ = ensure_ports(&app);
    Ok(status(&app, &state))
}

/// Ask FL's Link script to introduce itself (what it can do in this FL version).
#[tauri::command]
pub async fn fl_link_ping(app: tauri::AppHandle, state: tauri::State<'_, State>) -> Response<LinkStatus> {
    use_fl_files(&app);
    let before = reply_count();
    send(&app, KIND_HELLO, &json!({"app": "R9-CLOUD"})).map_err(err)?;
    let _ = wait_reply(KIND_HELLO_REPLY, before, Duration::from_secs(3)).await;
    Ok(status(&app, &state))
}

/// Ask FL's Link script, now, about the open project: its window title and
/// whether it has unsaved changes. None when FL does not answer (not open, or
/// the script not on).
pub async fn ask_open_project(app: &tauri::AppHandle) -> Option<Value> {
    let before = reply_count();
    send(app, KIND_HELLO, &json!({"app": "R9-CLOUD"})).ok()?;
    wait_reply(KIND_HELLO_REPLY, before, Duration::from_millis(1500)).await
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

#[tauri::command]
pub fn chords_save_link_settings(app: tauri::AppHandle, state: tauri::State<'_, State>, settings: LinkSettings) -> Response<LinkStatus> {
    save_settings(&state, &settings).map_err(err)?;
    write_bridge_settings(&app, &settings, 0).map_err(err)?;
    // Always (re)register: the page may have paused it while recording.
    apply_shortcut(&app, &settings.shortcut).map_err(err)?;
    Ok(status(&app, &state))
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_import_rides_in_the_chords_script_settings() {
        let settings = LinkSettings::default();
        let request = ImportRequest {
            name: "Song".into(),
            chords: vec![(0.0, 4.0, Some(9), Some("min".into()), None), (4.0, 6.5, None, None, None)],
            bass: true,
            bass_channel: None,
            tempo: Some(120.0),
            notes: vec![(0.0, 1.5, 64, 0.8)],
            bass_notes: vec![],
        };
        let body = import_body(&settings, &request, 99);
        assert_eq!(body["import"]["notes"][0], json!([0.0, 1.5, 64, 0.800000011920929]));
        assert_eq!(body["armed_until"], 99);
        assert_eq!(body["import"]["bass"], true);
        assert_eq!(body["import"]["chords"][0], json!([0.0, 4.0, 9, "min", null]));
        let script = script_with(body);
        assert!(script.contains("\"import\": {") || script.contains("\"import\":{"));
        assert!(!script.contains(QUICK_PLACEHOLDER));
    }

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
    fn default_settings_are_the_sam_cha_preset() {
        let settings = LinkSettings::default();
        assert_eq!(settings.shortcut, DEFAULT_SHORTCUT);
        assert_eq!(settings.options["rhythm"], "Sam Cha");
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
        let script = quick_script_for(&settings, 0);
        assert!(!script.contains(QUICK_PLACEHOLDER));
        let line = script.lines().find(|l| l.starts_with("R9_SETTINGS = json.loads(r'''")).expect("settings line");
        let body = line.trim_start_matches("R9_SETTINGS = json.loads(r'''").trim_end_matches("''')");
        assert!(!body.contains("'''"));
        let parsed: Value = serde_json::from_str(body).expect("valid JSON inside the raw string");
        assert_eq!(parsed["chord_channel"], "Serum '''Pad\" 2");
        assert_eq!(parsed["options"]["rhythm"], "Sam Cha");
    }

    #[test]
    fn timeouts_say_which_step_failed() {
        assert!(explain_timeout(None).contains("did not answer"));
        assert!(explain_timeout(Some(&json!({"mode": "cut-paste", "trace": []}))).contains("previous"));
        let only_key = json!({"mode": "menu", "trace": ["1.00 key press from R9-CLOUD {}", "1.10 tools menu"]});
        let text = explain_timeout(Some(&only_key));
        assert!(text.contains("did not run") && text.contains("Details: 1.00 key press"), "{text}");
        let changed = json!({"mode": "menu", "trace": ["1 key press from R9-CLOUD {}", "2 tools menu", "3 FL changed flags=131328"]});
        assert!(explain_timeout(Some(&changed)).contains("not moved"));
    }

    #[test]
    fn only_scripts_named_after_ours_block_the_menu() {
        let names: Vec<String> = ["Arpeggiator", "Select by velocity and more", "zz mine", "~ tilde", "R9 Bass to Chords", "\u{266b} R9 Chords to Next Pattern"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(after_ours(&names, false).is_empty(), "{:?}", after_ours(&names, false));
        let mut with_emoji = names.clone();
        with_emoji.push("\u{2728} sparkle".into());
        assert_eq!(after_ours(&with_emoji, false), vec!["\u{2728} sparkle".to_string()]);
        // Windows: symbols come first; only letters after "zzz r9" are in the way.
        with_emoji.push("zzz R9 Chords to Next Pattern".into());
        assert!(after_ours(&with_emoji, true).is_empty(), "{:?}", after_ours(&with_emoji, true));
        with_emoji.push("\u{e04} \u{e40}\u{e1e}\u{e25}\u{e07}".into());
        assert_eq!(after_ours(&with_emoji, true).len(), 1);
    }

    #[test]
    fn shortcut_strings_parse() {
        use tauri_plugin_global_shortcut::Shortcut;
        for accelerator in [DEFAULT_SHORTCUT, "Alt+K", "Alt+Shift+C", "CommandOrControl+Alt+J", "Alt+Backquote", "Alt+E", "Alt+Minus", "Alt+F5", "Alt+Digit1", "Alt+1", "CommandOrControl+Shift+9"] {
            assert!(accelerator.parse::<Shortcut>().is_ok(), "{accelerator}");
        }
    }

    #[test]
    fn scripts_put_in_fl_are_plain_ascii() {
        assert!(LINK_SCRIPT.is_ascii() && QUICK_SCRIPT.is_ascii());
        let settings = LinkSettings { chord_channel: "เปียโน \u{1F3B9}".into(), ..Default::default() };
        let script = quick_script_for(&settings, 0);
        assert!(script.is_ascii());
        let json = script.split("json.loads(r'''").nth(1).unwrap().split("'''").next().unwrap();
        assert_eq!(serde_json::from_str::<Value>(json).unwrap()["chord_channel"], "เปียโน \u{1F3B9}");
    }

    #[test]
    fn long_answers_arrive_in_pieces() {
        let channels: Vec<String> = (0..120).map(|i| format!("Channel {i}")).collect();
        let whole = encode(KIND_HELLO_REPLY, &json!({"channels": channels}));
        assert!(whole.len() > 1024);
        let mut assembler = Assembler::default();
        let pieces: Vec<&[u8]> = whole.chunks(1024).collect();
        for piece in &pieces[..pieces.len() - 1] {
            assert_eq!(assembler.push(piece), None);
        }
        assert_eq!(assembler.push(pieces[pieces.len() - 1]), Some(whole.clone()));
        // The next message starts clean, a lost start is skipped, notes are not ours.
        assert_eq!(assembler.push(&whole[1024..]), None);
        assert_eq!(assembler.push(&[0x90, 60, 100]), None);
        assert_eq!(assembler.push(&whole), Some(whole));
    }

    #[test]
    fn answers_are_still_found_after_many_of_them() {
        let mut s = Shared::default();
        for i in 0..100 {
            s.keep(KIND_HELLO_REPLY, json!(i));
        }
        let before = s.received;
        assert!(s.answer(KIND_RUN_REPLY, before).is_none());
        s.keep(KIND_RUN_REPLY, json!({"ok": true}));
        assert_eq!(s.answer(KIND_RUN_REPLY, before), Some(&json!({"ok": true})));
        assert!(s.answer(KIND_HELLO_REPLY, before).is_none());
    }

    #[test]
    fn own_messages_and_repeats_are_not_answers() {
        assert!(!from_fl(KIND_HELLO) && !from_fl(KIND_RUN) && !from_fl(KIND_TRACE) && !from_fl(KIND_IMPORT));
        let mut s = Shared::default();
        let message = encode(KIND_RUN_REPLY, &json!({"ok": true}));
        assert!(!s.is_repeat(&message));
        assert!(s.is_repeat(&message));
        assert!(!s.is_repeat(&encode(KIND_RUN_REPLY, &json!({"ok": false}))));
    }
}
