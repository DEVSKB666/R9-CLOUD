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

/// What a project analysis reads out of a `.flp`.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct FlpInfo {
    /// Project tempo in BPM, when present and plausible.
    pub bpm: Option<f64>,
    /// Distinct generator/effect names the project references (native plugins
    /// and, for VST hosts, the wrapper). Generic wrappers are dropped.
    pub plugins: Vec<String>,
}

const EVT_TEMPO: u8 = 156; // dword: tempo in milli-BPM.
const EVT_DEF_PLUGIN_NAME: u8 = 201; // text: native plugin identifier.
const EVT_PLUGIN_NAME: u8 = 203; // text: plugin instance display name.

/// Walk a project's event stream (every event's size is known from its id
/// class) and read its tempo and the plugins it references. Bounds-checked:
/// a malformed stream stops the walk, it never reads out of range.
pub fn analyze(bytes: &[u8]) -> Result<FlpInfo> {
    ensure!(bytes.len() >= 22 && &bytes[..4] == b"FLhd", "Not an FL Studio project");
    // The event data follows the "FLdt" chunk header (4-byte tag + 4-byte length).
    let start = find(bytes, b"FLdt").map(|p| p + 8).unwrap_or(22).min(bytes.len());
    let mut info = FlpInfo::default();
    let mut seen = std::collections::HashSet::new();
    let mut at = start;
    while at < bytes.len() {
        let id = bytes[at];
        at += 1;
        if id < 0x40 {
            at += 1;
        } else if id < 0x80 {
            at += 2;
        } else if id < 0xC0 {
            if id == EVT_TEMPO {
                if let Some(raw) = bytes.get(at..at + 4) {
                    let milli = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                    let bpm = f64::from(milli) / 1000.0;
                    if info.bpm.is_none() && (10.0..=1000.0).contains(&bpm) {
                        info.bpm = Some((bpm * 1000.0).round() / 1000.0);
                    }
                }
            }
            at += 4;
        } else {
            // Text/data event: 7-bit varint length, then the payload.
            let mut size = 0usize;
            let mut shift = 0;
            while let Some(&byte) = bytes.get(at) {
                at += 1;
                size |= ((byte & 0x7f) as usize) << shift;
                shift += 7;
                if byte & 0x80 == 0 || shift > 28 {
                    break;
                }
            }
            if (id == EVT_PLUGIN_NAME || id == EVT_DEF_PLUGIN_NAME) && size >= 2 && size % 2 == 0 {
                if let Some(data) = bytes.get(at..at + size) {
                    let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    if let Ok(text) = String::from_utf16(&units) {
                        let name = text.trim_end_matches('\0').trim();
                        if plugin_name_ok(name) && seen.insert(name.to_ascii_lowercase()) {
                            info.plugins.push(name.to_string());
                        }
                    }
                }
            }
            at = at.saturating_add(size);
        }
    }
    info.plugins.sort();
    Ok(info)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn plugin_name_ok(name: &str) -> bool {
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    // Generic hosts carry no dependency information of their own.
    !["fruity wrapper", "wrapper", "vst", "vst2", "vst3", "midi out", "control surface"].contains(&lower.as_str())
        && !lower.contains("wrapper")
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
