//! FL Studio projects (.flp): the audio files a project uses, and the
//! projects FL opened last (its MRU list and autosaves), so a song can be
//! picked from the project it is being remade in.

use anyhow::{ensure, Context, Result};
use std::path::{Path, PathBuf};

/// Event id of a channel's sample file name (UTF-16LE text).
const SAMPLE_FILE_NAME: u8 = 196;
const AUDIO: [&str; 9] = ["wav", "mp3", "flac", "aif", "aiff", "m4a", "ogg", "aac", "wv"];

/// Every sample file name in a project, in order, as FL wrote them.
///
/// The project is a stream of events, but newer FL versions add events whose
/// sizes older readers cannot know, so this looks for the sample-name events
/// themselves: id 196, a 7-bit varint length, then UTF-16LE text ending in a
/// zero, that reads as an absolute path (or one from FL's own folders).
pub fn sample_paths(bytes: &[u8]) -> Result<Vec<String>> {
    ensure!(bytes.len() >= 14 && &bytes[..4] == b"FLhd", "Not an FL Studio project");
    let mut out = Vec::new();
    let mut at = 0;
    while at + 2 < bytes.len() {
        if bytes[at] != SAMPLE_FILE_NAME {
            at += 1;
            continue;
        }
        let mut size = 0usize;
        let mut shift = 0;
        let mut i = at + 1;
        while let Some(&byte) = bytes.get(i) {
            i += 1;
            size |= ((byte & 0x7f) as usize) << shift;
            shift += 7;
            if byte & 0x80 == 0 || shift > 21 {
                break;
            }
        }
        match bytes.get(i..i + size) {
            Some(data) if size >= 6 && size % 2 == 0 && data[size - 2..] == [0, 0] => {
                let units: Vec<u16> = data[..size - 2].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                match String::from_utf16(&units) {
                    Ok(text) if looks_like_path(&text) => {
                        out.push(text);
                        at = i + size;
                    }
                    _ => at += 1,
                }
            }
            _ => at += 1,
        }
    }
    Ok(out)
}

/// Whether a plugin makes sound (a channel generator) or processes it (a
/// mixer insert effect).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    Instrument,
    Effect,
}

impl PluginKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PluginKind::Instrument => "instrument",
            PluginKind::Effect => "effect",
        }
    }
}

/// A plugin a project uses.
#[derive(Clone, Debug, serde::Serialize)]
pub struct FlpPlugin {
    /// Product name, e.g. "Sylenth1", "FabFilter Pro-Q 3", "Sytrus".
    pub name: String,
    /// Maker as the plugin reports it ("Image-Line" for FL's own plugins).
    pub vendor: String,
    pub kind: PluginKind,
    /// FL Studio's own plugin (ships with FL) rather than a third-party VST/AU.
    pub native: bool,
    /// How many times the project loads it.
    pub instances: u32,
}

/// What a project analysis reads out of a `.flp`.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct FlpInfo {
    /// Project tempo in BPM, when present and plausible.
    pub bpm: Option<f64>,
    /// Musical key estimated from the notes in the project's patterns, e.g.
    /// "B major". FL does not store a key, so this is computed.
    pub key: Option<String>,
    /// FL Studio version that saved the project, e.g. "26.1.3.5336".
    pub fl_version: String,
    /// Saved by a licensed FL. Unlicensed saves scramble values, so tempo and
    /// key are not read from them.
    pub licensed: bool,
    /// The whole event stream parsed cleanly to its end.
    pub reliable: bool,
    /// Plugins used, instruments first, each once.
    pub plugins: Vec<FlpPlugin>,
}

const EVT_CHANNEL_TYPE: u8 = 21; // byte: 0 sampler, 2 native, 3 layer, 4 instrument, 5 automation.
const EVT_LICENSED: u8 = 28; // byte: 1 when saved by a licensed FL.
const EVT_CHANNEL_NEW: u8 = 64; // word: starts a channel (its rack index).
const EVT_SLOT_INDEX: u8 = 98; // word: ends a mixer insert slot.
const EVT_TEMPO: u8 = 156; // dword: tempo in milli-BPM.
const EVT_FL_VERSION: u8 = 199; // ASCII text.
const EVT_DEF_PLUGIN_NAME: u8 = 201; // UTF-16: plugin's internal name ("Fruity Wrapper" for VSTs).
const EVT_PLUGIN_NAME: u8 = 203; // UTF-16: display name (for a sampler, the sample's name).
const EVT_PLUGIN_DATA: u8 = 213; // plugin state; for VSTs a list of described fields.
const EVT_NOTES: u8 = 224; // pattern notes, 24 bytes each.
const EVT_INSERT_FLAGS: u8 = 236; // starts a mixer insert.

/// Payload size of an event, from its id. FL sizes ids by range (byte, word,
/// dword, then varint-prefixed), except event 172 that FL 25.2+ writes with a
/// 3-byte payload; reading it as a dword loses every event after it.
fn fixed_size(id: u8) -> Option<usize> {
    match id {
        172 => Some(3),
        0..=0x3F => Some(1),
        0x40..=0x7F => Some(2),
        0x80..=0xBF => Some(4),
        _ => None,
    }
}

/// Call `f(id, payload)` for every event in order. Returns whether the stream
/// ended exactly at the end of the file (a clean parse); a truncated or
/// unreadable event stops the walk without reading out of range.
fn walk(bytes: &[u8], mut f: impl FnMut(u8, &[u8])) -> bool {
    // The event data follows the "FLdt" chunk header (4-byte tag + 4-byte length).
    let mut at = find(bytes, b"FLdt").map(|p| p + 8).unwrap_or(22).min(bytes.len());
    while at < bytes.len() {
        let id = bytes[at];
        at += 1;
        let size = match fixed_size(id) {
            Some(size) => size,
            None => {
                let mut size = 0usize;
                let mut shift = 0;
                loop {
                    let Some(&byte) = bytes.get(at) else { return false };
                    at += 1;
                    size |= ((byte & 0x7f) as usize) << shift;
                    shift += 7;
                    if byte & 0x80 == 0 {
                        break;
                    }
                    if shift > 28 {
                        return false;
                    }
                }
                size
            }
        };
        let Some(data) = at.checked_add(size).and_then(|end| bytes.get(at..end)) else { return false };
        f(id, data);
        at += size;
    }
    true
}

fn utf16(data: &[u8]) -> String {
    let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units).trim_end_matches('\0').trim().to_string()
}

#[derive(Default)]
struct Vst {
    name: String,
    vendor: String,
    path: String,
}

/// The described fields of a VST's plugin state: a u32 header, then entries of
/// u32 id, u64 length, data. 54 = name, 55 = file path, 56 = vendor.
fn vst_fields(data: &[u8]) -> Vst {
    let mut out = Vst::default();
    let mut p = 4usize;
    while p + 12 <= data.len() {
        let id = u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
        let len = u64::from_le_bytes(data[p + 4..p + 12].try_into().unwrap_or([0; 8]));
        p += 12;
        let Some(len) = usize::try_from(len).ok().filter(|&n| n <= data.len() - p) else { break };
        let text = String::from_utf8_lossy(&data[p..p + len]).trim_end_matches('\0').trim().to_string();
        match id {
            54 => out.name = text,
            55 => out.path = text,
            56 => out.vendor = text,
            _ => {}
        }
        p += len;
    }
    out
}

/// One plugin slot met in the stream: a channel generator or a mixer effect.
struct Slot {
    internal: String,
    display: String,
    vst: Option<Vst>,
    kind: PluginKind,
    channel: Option<u16>,
}

/// FL's own plugins that are not dependencies a producer would install.
fn pseudo_plugin(internal: &str) -> bool {
    let lower = internal.to_ascii_lowercase();
    lower.is_empty()
        || ["sampler", "audio clip", "layer", "automation clip", "midi out", "control surface"].contains(&lower.as_str())
}

/// Generators whose notes are drum hits, not pitches.
fn drum_generator(internal: &str) -> bool {
    let lower = internal.to_ascii_lowercase();
    ["fpc", "drumaxx", "slicex", "fruity slicer", "fruity drumsynth live", "drumpad"].contains(&lower.as_str())
}

/// Drop FL's "#2" instance suffix and Waves' channel-layout suffixes.
fn tidy_name(name: &str) -> String {
    let mut name = name.trim();
    if let Some((base, n)) = name.rsplit_once(" #") {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            name = base.trim();
        }
    }
    for suffix in [" Stereo", " Mono", " (s)", " (m)"] {
        if let Some(base) = name.strip_suffix(suffix) {
            name = base.trim();
        }
    }
    // Build/arch tokens some makers put in the name ("Spire x64 v1.5.11").
    loop {
        let Some((base, last)) = name.rsplit_once(' ') else { break };
        let token = last.to_ascii_lowercase();
        let token = token.trim_matches(|c| c == '(' || c == ')');
        let version = token.strip_prefix('v').is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'));
        if version || ["x64", "x86", "64-bit", "32-bit", "64bit"].contains(&token) {
            name = base.trim();
        } else {
            break;
        }
    }
    name.to_string()
}

/// The product name, maker and nativeness of a slot, or `None` for a slot
/// that is not a plugin dependency (a sampler, an empty slot, …).
fn identify(slot: &Slot) -> Option<(String, String, bool)> {
    if slot.internal.eq_ignore_ascii_case("fruity wrapper") {
        let vst = slot.vst.as_ref();
        let reported = vst.map(|v| v.name.trim()).unwrap_or("");
        let vendor = vst.map(|v| v.vendor.clone()).unwrap_or_default();
        let shell = reported.to_ascii_lowercase().starts_with("waveshell");
        // An internal id ("uaudio_teletronix_la-2a_tc") reads worse than the
        // name FL shows for it.
        let id_like = reported.contains('_') && !reported.chars().any(|c| c.is_ascii_uppercase());
        let name = if reported.is_empty() || shell || (id_like && !slot.display.is_empty()) {
            if slot.display.is_empty() {
                // Last resort: the plugin file's name.
                vst.and_then(|v| Path::new(&v.path.replace('\\', "/")).file_stem().map(|s| s.to_string_lossy().into_owned()))
                    .unwrap_or_default()
            } else {
                slot.display.clone()
            }
        } else {
            reported.replace('_', " ")
        };
        let name = tidy_name(&name);
        return plugin_name_ok(&name).then_some((name, vendor, false));
    }
    if pseudo_plugin(&slot.internal) || !plugin_name_ok(&slot.internal) {
        return None;
    }
    Some((slot.internal.clone(), "Image-Line".to_string(), true))
}

/// Walk a project's event stream and read its tempo, version, the plugins it
/// uses and a key estimated from its notes.
pub fn analyze(bytes: &[u8]) -> Result<FlpInfo> {
    ensure!(bytes.len() >= 22 && &bytes[..4] == b"FLhd", "Not an FL Studio project");
    let mut info = FlpInfo { licensed: true, ..Default::default() };
    let mut mixer = false;
    let mut channel: Option<u16> = None;
    let mut channel_type: std::collections::HashMap<u16, u8> = Default::default();
    let mut slots: Vec<Slot> = Vec::new();
    let mut open = false; // the last slot can still take its display name / data
    let mut notes: Vec<(u16, u32, u16)> = Vec::new(); // (channel, length, key)

    let reliable = walk(bytes, |id, data| match id {
        EVT_LICENSED => info.licensed = data.first() == Some(&1),
        EVT_FL_VERSION if info.fl_version.is_empty() => {
            info.fl_version = String::from_utf8_lossy(data).trim_end_matches('\0').trim().to_string();
        }
        EVT_TEMPO if info.bpm.is_none() => {
            let bpm = f64::from(u32::from_le_bytes([data[0], data[1], data[2], data[3]])) / 1000.0;
            if (10.0..=1000.0).contains(&bpm) {
                info.bpm = Some((bpm * 1000.0).round() / 1000.0);
            }
        }
        EVT_CHANNEL_NEW if !mixer => {
            channel = Some(u16::from_le_bytes([data[0], data[1]]));
            open = false;
        }
        EVT_CHANNEL_TYPE if !mixer => {
            if let Some(ch) = channel {
                channel_type.insert(ch, data[0]);
            }
        }
        EVT_INSERT_FLAGS => {
            mixer = true;
        }
        EVT_SLOT_INDEX => {
            mixer = true;
            open = false;
        }
        EVT_DEF_PLUGIN_NAME => {
            slots.push(Slot {
                internal: utf16(data),
                display: String::new(),
                vst: None,
                kind: if mixer { PluginKind::Effect } else { PluginKind::Instrument },
                channel: if mixer { None } else { channel },
            });
            open = true;
        }
        EVT_PLUGIN_NAME if open => {
            if let Some(slot) = slots.last_mut().filter(|s| s.display.is_empty()) {
                slot.display = utf16(data);
            }
        }
        EVT_PLUGIN_DATA if open => {
            if let Some(slot) = slots.last_mut().filter(|s| s.vst.is_none() && s.internal.eq_ignore_ascii_case("fruity wrapper")) {
                slot.vst = Some(vst_fields(data));
            }
        }
        EVT_NOTES => {
            for note in data.chunks_exact(24) {
                let rack = u16::from_le_bytes([note[6], note[7]]);
                let length = u32::from_le_bytes([note[8], note[9], note[10], note[11]]);
                let key = u16::from_le_bytes([note[12], note[13]]);
                notes.push((rack, length, key));
            }
        }
        _ => {}
    });
    info.reliable = reliable;

    if !info.licensed {
        info.bpm = None;
    }

    // Plugins: one entry per product, counting its instances.
    let mut by_key: std::collections::BTreeMap<String, FlpPlugin> = Default::default();
    for slot in &slots {
        let Some((name, vendor, native)) = identify(slot) else { continue };
        let key: String = name.to_ascii_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        let entry = by_key.entry(key).or_insert(FlpPlugin { name, vendor: String::new(), kind: slot.kind, native, instances: 0 });
        entry.instances += 1;
        if entry.vendor.is_empty() {
            entry.vendor = vendor; // some instances omit the maker
        }
        entry.kind = entry.kind.min(slot.kind); // used as an instrument anywhere → instrument
    }
    info.plugins = by_key.into_values().collect();
    info.plugins.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())));

    // Key: pitch classes of the notes played by pitched generators (not
    // samplers, which mostly fire drum hits at one pitch), weighted by length.
    if info.licensed && info.reliable {
        let pitched: std::collections::HashSet<u16> = slots
            .iter()
            .filter(|s| s.kind == PluginKind::Instrument && !drum_generator(&s.internal))
            .filter_map(|s| s.channel)
            .filter(|ch| matches!(channel_type.get(ch), Some(2 | 4)))
            .collect();
        let mut chroma = [0f32; 12];
        let mut count = 0usize;
        for &(rack, length, key) in &notes {
            if pitched.contains(&rack) {
                chroma[usize::from(key % 12)] += length.max(1) as f32;
                count += 1;
            }
        }
        if count >= 32 {
            info.key = crate::audio::key_from_chroma(&chroma);
        }
    }
    Ok(info)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn plugin_name_ok(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

fn looks_like_path(text: &str) -> bool {
    let b = text.as_bytes();
    let absolute = text.starts_with('/') || text.starts_with('%') || text.starts_with("\\\\") || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':');
    absolute && !text.chars().any(|c| c.is_control())
}

/// A sample path as a file on this computer: FL's `%FLStudioUserData%` and
/// `%FLStudioFactoryData%` filled in.
pub fn resolve(path: &str, home: &Path) -> PathBuf {
    let user = home.join("Documents/Image-Line/FL Studio");
    let factory = Path::new("/Applications/FL Studio 2025.app/Contents/Resources/FL");
    let replaced = path
        .replace("%FLStudioUserData%", &user.to_string_lossy())
        .replace("%FLStudioFactoryData%", &factory.to_string_lossy());
    PathBuf::from(replaced)
}

/// Length of an audio file in seconds, read from its header.
pub fn audio_seconds(path: &Path) -> Option<f64> {
    use symphonia::core::{formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint};
    let file = std::fs::File::open(path).ok()?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .ok()?;
    let track = probed.format.default_track()?;
    let frames = track.codec_params.n_frames?;
    let rate = track.codec_params.sample_rate?;
    Some(frames as f64 / rate as f64)
}

/// A song in a project: an audio file long enough to be one (not a one-shot
/// or a loop).
#[derive(Clone, Debug, serde::Serialize)]
pub struct Song {
    pub path: String,
    pub name: String,
    pub seconds: f64,
}

/// The project's songs: audio files that exist and run at least `min_seconds`,
/// each once, in the project's order.
pub fn songs(project: &Path, home: &Path, min_seconds: f64) -> Result<Vec<Song>> {
    let bytes = std::fs::read(project).with_context(|| format!("Cannot read {}", project.display()))?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in sample_paths(&bytes)? {
        let path = resolve(&raw, home);
        let audio = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()));
        if !audio || !seen.insert(path.clone()) || !path.is_file() {
            continue;
        }
        let Some(seconds) = audio_seconds(&path) else { continue };
        if seconds < min_seconds {
            continue;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        out.push(Song { path: path.to_string_lossy().into_owned(), name, seconds });
    }
    Ok(out)
}

/// Audio file paths anywhere in reg.xml (FL's browser and sample MRU lists).
pub fn audio_paths(reg_xml: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for piece in reg_xml.split("</Value>") {
        let Some(open) = piece.rfind('>') else { continue };
        let text = unescape(&piece[open + 1..]);
        let audio = Path::new(&text)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()));
        if audio && text.starts_with('/') && !out.contains(&PathBuf::from(&text)) {
            out.push(PathBuf::from(text));
        }
    }
    out
}

/// A channel name as FL gives it for a file ("Song", "Song #2", "Song.wav")
/// back to the file's stem.
pub fn clip_stem(name: &str) -> String {
    let mut name = name.trim();
    if let Some((base, n)) = name.rsplit_once(" #") {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            name = base;
        }
    }
    if let Some((base, ext)) = name.rsplit_once('.') {
        if AUDIO.contains(&ext.to_ascii_lowercase().as_str()) {
            name = base;
        }
    }
    name.to_string()
}

pub fn is_audio(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.contains(&e.to_ascii_lowercase().as_str()))
}

/// Project paths in FL's recent list, newest first: the `MRU` values under
/// the newest `FL Studio NN` key of reg.xml (each FL version keeps its own;
/// other MRU lists there hold audio files).
pub fn recent_projects(reg_xml: &str) -> Vec<PathBuf> {
    mru(reg_xml).into_iter().max_by_key(|(v, _)| *v).map(|(_, list)| list).unwrap_or_default()
}

/// Every FL version's recent projects, newest version first.
pub fn all_recent_projects(reg_xml: &str) -> Vec<PathBuf> {
    let mut lists = mru(reg_xml);
    lists.sort_by_key(|(v, _)| std::cmp::Reverse(*v));
    lists.into_iter().flat_map(|(_, list)| list).collect()
}

/// The `.flp` values of each `FL Studio NN/MRU` key, by version.
fn mru(reg_xml: &str) -> Vec<(u32, Vec<PathBuf>)> {
    let mut stack: Vec<String> = Vec::new();
    let mut lists: Vec<(u32, Vec<PathBuf>)> = Vec::new();
    let mut rest = reg_xml;
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[1..close];
        let after = &rest[close + 1..];
        if let Some(name) = tag.strip_prefix("Key Name=\"") {
            if !tag.ends_with('/') {
                stack.push(unescape(name.split('"').next().unwrap_or_default()));
            }
        } else if tag == "/Key" {
            stack.pop();
        } else if tag.starts_with("Value ") && !tag.ends_with('/') && stack.last().is_some_and(|k| k == "MRU") {
            let version = stack
                .len()
                .checked_sub(2)
                .and_then(|i| stack[i].strip_prefix("FL Studio "))
                .and_then(|v| v.trim().parse::<u32>().ok());
            let text = unescape(&after[..after.find("</Value>").unwrap_or(0)]);
            if let Some(version) = version {
                if text.to_ascii_lowercase().ends_with(".flp") {
                    let path = PathBuf::from(text);
                    match lists.iter_mut().find(|(v, _)| *v == version) {
                        Some((_, list)) if !list.contains(&path) => list.push(path),
                        Some(_) => {}
                        None => lists.push((version, vec![path])),
                    }
                }
            }
        }
        rest = after;
    }
    lists
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_event(id: u8, text: &str) -> Vec<u8> {
        let mut data: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        data.extend([0, 0]);
        let mut out = vec![id];
        let mut size = data.len();
        loop {
            let byte = (size & 0x7f) as u8;
            size >>= 7;
            if size == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
        out.extend(data);
        out
    }

    fn project(events: &[Vec<u8>]) -> Vec<u8> {
        let body: Vec<u8> = events.concat();
        let mut out = b"FLhd".to_vec();
        out.extend(6u32.to_le_bytes());
        out.extend([0, 0, 1, 0, 96, 0]);
        out.extend(b"FLdt");
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn sample_names_come_out_of_the_events() {
        let long = "x".repeat(100); // a length over 127 bytes needs two varint bytes
        let bytes = project(&[
            vec![10, 1],         // byte event
            vec![66, 1, 2],      // word event
            vec![130, 1, 2, 3, 4], // dword event
            text_event(196, "/Songs/Song A.flac"),
            text_event(203, "Channel name"),
            text_event(196, &format!("%FLStudioUserData%/{long}.wav")),
        ]);
        let paths = sample_paths(&bytes).unwrap();
        assert_eq!(paths[0], "/Songs/Song A.flac");
        assert!(paths[1].starts_with("%FLStudioUserData%/xxx"));
        assert_eq!(paths.len(), 2);
        let home = Path::new("/Users/me");
        assert_eq!(resolve(&paths[1], home), PathBuf::from(format!("/Users/me/Documents/Image-Line/FL Studio/{long}.wav")));
        assert!(sample_paths(b"RIFF....").is_err());
        // an event this reader does not know does not hide the ones after it
        let mut odd = project(&[vec![172, 1, 1, 0], text_event(196, "/Songs/B.wav")]);
        odd.extend(text_event(196, "not a path"));
        assert_eq!(sample_paths(&odd).unwrap(), vec!["/Songs/B.wav"]);
    }

    #[test]
    fn songs_are_long_audio_files_that_exist() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, seconds: f64| {
            let path = dir.path().join(name);
            let audio = crate::audio::Audio { sample_rate: 8000, channels: 1, samples: vec![0.0; (seconds * 8000.0) as usize] };
            crate::audio::write_wav(&path, &audio).unwrap();
            path.to_string_lossy().into_owned()
        };
        let song = write("Song.wav", 40.0);
        let kick = write("Kick.wav", 0.5);
        let flp = dir.path().join("p.flp");
        std::fs::write(&flp, project(&[text_event(196, &kick), text_event(196, &song), text_event(196, &song), text_event(196, "/nope/Gone.wav")])).unwrap();
        let found = songs(&flp, dir.path(), 30.0).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Song");
        assert!((found[0].seconds - 40.0).abs() < 0.01);
    }

    /// R9_FLP=project.flp cargo test -p r9-cloud-library --lib flp::tests::real -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_project() {
        let bytes = std::fs::read(std::env::var("R9_FLP").expect("R9_FLP")).unwrap();
        for path in sample_paths(&bytes).unwrap() {
            eprintln!("{path}");
        }
        let info = analyze(&bytes).unwrap();
        eprintln!(
            "FL {} licensed={} reliable={} bpm={:?} key={:?}",
            info.fl_version, info.licensed, info.reliable, info.bpm, info.key
        );
        for p in &info.plugins {
            eprintln!("  {:<10} {:<34} {:<24} native={} x{}", p.kind.as_str(), p.name, p.vendor, p.native, p.instances);
        }
    }

    fn byte(id: u8, v: u8) -> Vec<u8> {
        vec![id, v]
    }
    fn word(id: u8, v: u16) -> Vec<u8> {
        let mut out = vec![id];
        out.extend(v.to_le_bytes());
        out
    }
    fn dword(id: u8, v: u32) -> Vec<u8> {
        let mut out = vec![id];
        out.extend(v.to_le_bytes());
        out
    }
    fn data_event(id: u8, data: &[u8]) -> Vec<u8> {
        let mut out = vec![id];
        let mut size = data.len();
        loop {
            let b = (size & 0x7f) as u8;
            size >>= 7;
            if size == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
        out.extend(data);
        out
    }
    fn vst_blob(name: &str, vendor: &str, path: &str) -> Vec<u8> {
        let mut out = 10u32.to_le_bytes().to_vec();
        for (id, text) in [(1u32, "\u{1}"), (54, name), (55, path), (56, vendor)] {
            out.extend(id.to_le_bytes());
            out.extend((text.len() as u64).to_le_bytes());
            out.extend(text.as_bytes());
        }
        out
    }
    fn notes(channel: u16, keys: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, &key) in keys.iter().enumerate() {
            out.extend((i as u32 * 96).to_le_bytes()); // position
            out.extend(0u16.to_le_bytes()); // flags
            out.extend(channel.to_le_bytes()); // rack channel
            out.extend(96u32.to_le_bytes()); // length
            out.extend(key.to_le_bytes()); // key
            out.extend([0u8; 10]);
        }
        data_event(224, &out)
    }

    /// A project shaped like FL 26 writes them: event 172 (3-byte payload) early
    /// on, a VST instrument, a sampler named after its sample, a native synth with
    /// notes, then mixer effects including a Waves shell.
    fn modern_project(licensed: u8) -> Vec<u8> {
        let scale: Vec<u16> = [60, 64, 67, 60, 62, 65, 67, 69, 71, 72, 64, 67].repeat(4);
        project(&[
            data_event(199, b"26.1.3.5336\0"),
            byte(28, licensed),
            vec![172, 1, 1, 0],
            text_event(192, "FL Studio 26.1.3.5336"),
            dword(156, 136_000),
            word(64, 0),
            byte(21, 4),
            text_event(201, "Fruity Wrapper"),
            text_event(203, "My Lead"),
            data_event(213, &vst_blob("Sylenth1", "LennarDigital", "/Library/Audio/Plug-Ins/VST3/Sylenth1.vst3")),
            word(64, 1),
            byte(21, 0),
            text_event(203, "Crash3"),
            notes(1, &[60; 64]),
            word(64, 2),
            byte(21, 2),
            text_event(201, "Sytrus"),
            text_event(203, "Sytrus"),
            notes(2, &scale),
            word(64, 3),
            byte(21, 4),
            text_event(201, "Fruity Wrapper"),
            text_event(203, "Sylenth1 #2"),
            data_event(213, &vst_blob("Sylenth1", "LennarDigital", "/Library/Audio/Plug-Ins/VST3/Sylenth1.vst3")),
            data_event(236, &[0; 12]),
            text_event(201, "Fruity Parametric EQ 2"),
            word(98, 0),
            text_event(201, "Fruity Wrapper"),
            text_event(203, "S1 Imager Stereo"),
            data_event(213, &vst_blob("WaveShell1-VST3 15.0_x64", "Waves", "C:\\VST3\\WaveShell1-VST3 15.0_x64.vst3")),
            word(98, 1),
            text_event(201, "Fruity Wrapper"),
            text_event(203, "UADx LA-2A Tube Compressor"),
            data_event(213, &vst_blob("uaudio_teletronix_la-2a_tc", "Universal Audio (UADx)", "/x/uaudio.vst3")),
            word(98, 2),
        ])
    }

    #[test]
    fn modern_projects_give_tempo_plugins_and_key() {
        let info = analyze(&modern_project(1)).unwrap();
        assert!(info.reliable, "event 172 must not derail the walk");
        assert_eq!(info.fl_version, "26.1.3.5336");
        assert_eq!(info.bpm, Some(136.0));
        assert_eq!(info.key.as_deref(), Some("C major"));
        let names: Vec<(&str, PluginKind, u32)> = info.plugins.iter().map(|p| (p.name.as_str(), p.kind, p.instances)).collect();
        assert_eq!(
            names,
            vec![
                ("Sylenth1", PluginKind::Instrument, 2),
                ("Sytrus", PluginKind::Instrument, 1),
                ("Fruity Parametric EQ 2", PluginKind::Effect, 1),
                ("S1 Imager", PluginKind::Effect, 1),
                ("UADx LA-2A Tube Compressor", PluginKind::Effect, 1),
            ]
        );
        // A sampler's display name is its sample, never a plugin; nor is a renamed channel.
        assert!(info.plugins.iter().all(|p| p.name != "Crash3" && p.name != "My Lead"));
        let sylenth = &info.plugins[0];
        assert_eq!((sylenth.vendor.as_str(), sylenth.native), ("LennarDigital", false));
        assert!(info.plugins[1].native);
    }

    #[test]
    fn plugin_names_are_tidied() {
        assert_eq!(tidy_name("Spire x64 v1.5.11"), "Spire");
        assert_eq!(tidy_name("H-Delay Stereo"), "H-Delay");
        assert_eq!(tidy_name("Sylenth1 #2"), "Sylenth1");
        assert_eq!(tidy_name("FabFilter Pro-Q 3"), "FabFilter Pro-Q 3");
        assert_eq!(tidy_name("Serum 2"), "Serum 2");
    }

    #[test]
    fn unlicensed_saves_do_not_report_tempo_or_key() {
        let info = analyze(&modern_project(0)).unwrap();
        assert!(!info.licensed);
        assert_eq!(info.bpm, None);
        assert_eq!(info.key, None);
        assert!(!info.plugins.is_empty());
    }

    #[test]
    fn a_truncated_stream_is_unreliable_but_keeps_what_it_read() {
        let mut bytes = modern_project(1);
        // Cut the last event (a 3-byte word event) in half.
        bytes.truncate(bytes.len() - 1);
        let info = analyze(&bytes).unwrap();
        assert!(!info.reliable);
        assert_eq!(info.bpm, Some(136.0));
        assert_eq!(info.key, None);
    }

    #[test]
    fn clip_names_and_audio_paths() {
        assert_eq!(clip_stem("Jillian Rossi - On My Own"), "Jillian Rossi - On My Own");
        assert_eq!(clip_stem("Song #2"), "Song");
        assert_eq!(clip_stem("Song.flac"), "Song");
        assert_eq!(clip_stem("Mix v1.2"), "Mix v1.2");
        let xml = r#"<Key Name="MRU"><Value Name="0" Type="2">/a/Song.flac</Value><Value Name="1" Type="2">/a/b.flp</Value><Value Name="2" Type="2">/a/A &amp; B.wav</Value></Key>"#;
        assert_eq!(audio_paths(xml), vec![PathBuf::from("/a/Song.flac"), PathBuf::from("/a/A & B.wav")]);
    }

    #[test]
    fn recent_projects_from_fl_settings() {
        let xml = r#"<Key Name="Image-Line"><Key Name="Browser"><Key Name="MRU"><Value Name="0" Type="2">/a/song.wav</Value><Value Name="1" Type="2"/></Key></Key>
            <Key Name="Empty"/>
            <Key Name="FL Studio 25"><Key Name="MRU">
              <Value Name="0" Type="2">/Users/me/Downloads/โทรจิก/โทรจิก.flp</Value>
            </Key></Key>
            <Key Name="FL Studio 26"><Key Name="General"><Value Name="x" Type="2">1</Value></Key><Key Name="MRU">
              <Value Name="0" Type="2">/Users/me/ขึ้นใจ.flp</Value>
              <Value Name="1" Type="2">/Users/me/A &amp; B.flp</Value>
              <Value Name="2" Type="2">/Users/me/A &amp; B.flp</Value>
              <Value Name="3" Type="2"/>
            </Key></Key>
            <Key Name="FL Studio 20"><Key Name="MRU"><Value Name="0" Type="2">/old.flp</Value></Key></Key></Key>"#;
        assert_eq!(recent_projects(xml), vec![PathBuf::from("/Users/me/ขึ้นใจ.flp"), PathBuf::from("/Users/me/A & B.flp")]);
        assert_eq!(all_recent_projects(xml).len(), 4);
        assert_eq!(all_recent_projects(xml)[3], PathBuf::from("/old.flp"));
    }
}
