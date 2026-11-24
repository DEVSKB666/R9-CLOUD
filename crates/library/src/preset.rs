//! Read-only FL Studio preset metadata. Plugin state is skipped, never decoded or executed.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};

pub const MAX_PRESET_BYTES: u64 = 512 * 1024 * 1024;
const MAX_TEXT: u64 = 16 * 1024;
const MAX_EVENTS: usize = 500_000;
const MAX_METADATA: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub slot: u16,
    pub name: String,
    pub internal_name: String,
    pub plugin_kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    pub preset_type: String,
    pub saved_with_fl_version: Option<String>,
    pub plugin_chain: Vec<Plugin>,
    #[serde(default)]
    pub empty_slots: Vec<u16>,
    pub inspection_status: String,
    pub required_plugins: Vec<String>,
}
impl Default for Inspection {
    fn default() -> Self {
        Self {
            preset_type: "unknown".into(),
            saved_with_fl_version: None,
            plugin_chain: vec![],
            empty_slots: vec![],
            inspection_status: "uninspected".into(),
            required_plugins: vec![],
        }
    }
}

/// Only bounded header/name events are read. Unknown events and opaque plugin data are sought over.
pub fn inspect<R: Read + Seek>(reader: &mut R, size: u64) -> Result<Inspection> {
    ensure!(
        size > 0 && size <= MAX_PRESET_BYTES,
        "Preset exceeds the 512 MB selected-asset limit"
    );
    reader.seek(SeekFrom::Start(0))?;
    let mut result = Inspection::default();
    result.inspection_status = "unsupported".into();
    if size < 14 {
        return Ok(result);
    }
    let mut header = [0; 8];
    reader.read_exact(&mut header)?;
    if &header[..4] != b"FLhd" {
        return Ok(result);
    }
    let length = u32::from_le_bytes(header[4..].try_into()?) as u64;
    if !(6..=1024 * 1024).contains(&length) || length + 8 > size {
        return Ok(result);
    }
    let mut format = [0; 2];
    reader.read_exact(&mut format)?;
    // Format 64 is a mixer state. Other FL formats are retained as opaque presets.
    if u16::from_le_bytes(format) != 64 {
        return Ok(result);
    }
    result.preset_type = "mixer".into();
    result.inspection_status = "partial".into();
    reader.seek(SeekFrom::Start(8 + length))?;
    while reader.stream_position()? + 8 <= size {
        reader.read_exact(&mut header)?;
        let length = u32::from_le_bytes(header[4..].try_into()?) as u64;
        let start = reader.stream_position()?;
        let Some(end) = start.checked_add(length).filter(|n| *n <= size) else {
            return Ok(result);
        };
        if &header[..4] == b"FLdt" {
            let complete = events(reader, end, &mut result)?;
            result.inspection_status = if complete { "complete" } else { "partial" }.into();
            for plugin in &result.plugin_chain {
                if plugin.plugin_kind != "built-in"
                    && !result.required_plugins.contains(&plugin.name)
                {
                    result.required_plugins.push(plugin.name.clone());
                }
            }
            return Ok(result);
        }
        reader.seek(SeekFrom::Start(end))?;
    }
    Ok(result)
}

fn events<R: Read + Seek>(reader: &mut R, end: u64, result: &mut Inspection) -> Result<bool> {
    let mut internal = String::new();
    let mut display = String::new();
    let mut metadata = 0u64;
    for _ in 0..MAX_EVENTS {
        if reader.stream_position()? == end {
            return Ok(internal.is_empty());
        }
        if reader.stream_position()? > end {
            return Ok(false);
        }
        let mut byte = [0];
        reader.read_exact(&mut byte)?;
        let event = byte[0];
        let length = match event {
            0..=63 => 1,
            64..=127 => 2,
            128..=191 => 4,
            _ => {
                let mut value = 0u64;
                let mut done = false;
                for shift in (0..35).step_by(7) {
                    if reader.stream_position()? >= end {
                        return Ok(false);
                    }
                    reader.read_exact(&mut byte)?;
                    value |= u64::from(byte[0] & 127) << shift;
                    if byte[0] & 128 == 0 {
                        done = true;
                        break;
                    }
                }
                if !done {
                    return Ok(false);
                }
                value
            }
        };
        let Some(next) = reader
            .stream_position()?
            .checked_add(length)
            .filter(|n| *n <= end)
        else {
            return Ok(false);
        };
        match event {
            98 => {
                let mut slot = [0; 2];
                reader.read_exact(&mut slot)?;
                if !internal.is_empty() {
                    let slot = u16::from_le_bytes(slot);
                    if slot > 127 || result.plugin_chain.len() >= 128 {
                        return Ok(false);
                    }
                    let wrapper = internal.eq_ignore_ascii_case("Fruity Wrapper");
                    let name = if display.is_empty() {
                        internal.clone()
                    } else {
                        display.clone()
                    };
                    let kind = if wrapper {
                        "external"
                    } else if internal.starts_with("Fruity ") {
                        "built-in"
                    } else {
                        "unknown"
                    };
                    if result.plugin_chain.iter().any(|p| p.slot == slot) {
                        return Ok(false);
                    }
                    result.plugin_chain.push(Plugin {
                        slot,
                        name,
                        internal_name: internal.clone(),
                        plugin_kind: kind.into(),
                    });
                    internal.clear();
                    display.clear();
                } else {
                    let slot = u16::from_le_bytes(slot);
                    if slot > 127 {
                        return Ok(false);
                    }
                    result.empty_slots.push(slot);
                }
            }
            199 | 201 | 203 => {
                if length > MAX_TEXT || metadata + length > MAX_METADATA {
                    return Ok(false);
                }
                metadata += length;
                let mut bytes = vec![0; length as usize];
                reader.read_exact(&mut bytes)?;
                let text = if event == 199 {
                    String::from_utf8_lossy(&bytes)
                        .trim_end_matches('\0')
                        .to_owned()
                } else if bytes.len() % 2 == 0 {
                    String::from_utf16_lossy(
                        &bytes
                            .chunks_exact(2)
                            .map(|b| u16::from_le_bytes([b[0], b[1]]))
                            .collect::<Vec<_>>(),
                    )
                    .trim_end_matches('\0')
                    .to_owned()
                } else {
                    return Ok(false);
                };
                // Never expose paths/control characters from a malicious preset.
                if text.len() > 1024
                    || text
                        .chars()
                        .any(|c| c.is_control() || c == '/' || c == '\\')
                {
                    return Ok(false);
                }
                match event {
                    199 => {
                        if text.chars().all(|c| c.is_ascii_digit() || c == '.') && !text.is_empty()
                        {
                            result.saved_with_fl_version = Some(text);
                        }
                    }
                    201 => {
                        if !internal.is_empty() {
                            return Ok(false);
                        }
                        internal = text;
                        display.clear();
                    }
                    203 => display = text,
                    _ => unreachable!(),
                }
            }
            _ => {
                reader.seek(SeekFrom::Start(next))?;
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn text(event: u8, value: &str) -> Vec<u8> {
        let bytes: Vec<u8> = value
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut out = vec![event, bytes.len() as u8];
        out.extend(bytes);
        out
    }
    fn fixture(events: &[u8]) -> Vec<u8> {
        let mut out = b"FLhd\x06\0\0\0\x40\0\0\0\0\0FLdt".to_vec();
        out.extend((events.len() as u32).to_le_bytes());
        out.extend(events);
        out
    }
    #[test]
    fn mixer_slots_and_external_requirements() {
        let mut events = vec![199, 6];
        events.extend(b"21.2\0\0");
        events.extend(text(201, "Fruity Wrapper"));
        events.extend(text(203, "Pro-Q 3"));
        events.extend([213, 4, 1, 2, 3, 4, 98, 0, 0, 98, 1, 0]);
        events.extend(text(201, "Fruity Parametric EQ 2"));
        events.extend([98, 2, 0]);
        let bytes = fixture(&events);
        let result = inspect(&mut Cursor::new(&bytes), bytes.len() as u64).unwrap();
        assert_eq!(result.inspection_status, "complete");
        assert_eq!(result.plugin_chain.len(), 2);
        assert_eq!(result.plugin_chain[1].slot, 2);
        assert_eq!(result.required_plugins, vec!["Pro-Q 3"]);
        assert_eq!(result.saved_with_fl_version.as_deref(), Some("21.2"));
        assert_eq!(result.empty_slots, vec![1]);
    }
    #[test]
    fn truncated_event_and_invalid_varint_are_partial() {
        for events in [
            vec![213, 100],
            vec![213, 255, 255, 255, 255, 255],
            vec![98, 0],
        ] {
            let bytes = fixture(&events);
            assert_eq!(
                inspect(&mut Cursor::new(&bytes), bytes.len() as u64)
                    .unwrap()
                    .inspection_status,
                "partial"
            );
        }
    }
    #[test]
    fn unsupported_format_stays_opaque() {
        let mut bytes = fixture(&[]);
        bytes[8] = 0;
        assert_eq!(
            inspect(&mut Cursor::new(&bytes), bytes.len() as u64)
                .unwrap()
                .inspection_status,
            "unsupported"
        );
    }
    #[test]
    fn skips_large_opaque_plugin_state() {
        let mut events = text(201, "Fruity Wrapper");
        events.extend(text(203, "Synth"));
        events.extend([213, 128, 128, 64]);
        events.resize(events.len() + 1024 * 1024, 7);
        events.extend([98, 0, 0]);
        let bytes = fixture(&events);
        assert_eq!(
            inspect(&mut Cursor::new(&bytes), bytes.len() as u64)
                .unwrap()
                .inspection_status,
            "complete"
        );
    }
    #[test]
    fn local_fixture_if_present() {
        let path = std::path::Path::new("/Users/macbookairm1/Downloads/DJLOY MEMBERSHIP/DJLOY MEMBERSHIP [DISCORD] MIX MASTER V.1.fst");
        if !path.exists() {
            return;
        }
        let size = std::fs::metadata(path).unwrap().len();
        let result = inspect(&mut std::fs::File::open(path).unwrap(), size).unwrap();
        assert_eq!(result.inspection_status, "complete");
        assert_eq!(result.saved_with_fl_version.as_deref(), Some("21.2.2.3914"));
        assert_eq!(
            result
                .plugin_chain
                .iter()
                .map(|p| p.slot)
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 5, 6, 7, 8, 9]
        );
        assert_eq!(result.required_plugins.len(), 4);
        assert_eq!(result.empty_slots, vec![4]);
    }
}
