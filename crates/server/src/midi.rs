//! Bounded Standard MIDI File preview. No plugin or event execution.
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

const MAX_TRACKS: usize = 128;
const MAX_NOTES: usize = 32_768;
const MAX_EVENTS: usize = 500_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Note {
    pub(crate) track: u16,
    pub(crate) pitch: u8,
    pub(crate) start: u64,
    pub(crate) length: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Midi {
    pub(crate) ticks_per_beat: u16,
    pub(crate) ticks: u64,
    pub(crate) tracks: Vec<String>,
    pub(crate) notes: Vec<Note>,
    pub(crate) tempo: Vec<(u64, u32)>,
    pub(crate) meter: Vec<(u64, u8, u8)>,
    pub(crate) truncated: bool,
}

fn take<'a>(reader: &mut &'a [u8], length: usize) -> Result<&'a [u8]> {
    let (head, tail) = reader.split_at_checked(length).context("Truncated MIDI data")?;
    *reader = tail;
    Ok(head)
}

fn byte(reader: &mut &[u8]) -> Result<u8> {
    Ok(take(reader, 1)?[0])
}

fn variable(reader: &mut &[u8]) -> Result<u32> {
    let mut result = 0;
    for _ in 0..4 {
        let value = byte(reader)?;
        result = (result << 7) | u32::from(value & 127);
        if value < 128 { return Ok(result); }
    }
    bail!("Invalid MIDI delta")
}

fn chunk<'a>(reader: &mut &'a [u8], signature: &[u8;4]) -> Result<&'a [u8]> {
    ensure!(take(reader, 4)? == signature, "Invalid MIDI chunk");
    let size = u32::from_be_bytes(take(reader, 4)?.try_into()?);
    take(reader, size as usize)
}

pub(crate) fn parse(mut bytes: &[u8]) -> Result<Midi> {
    let header = chunk(&mut bytes, b"MThd")?;
    ensure!(header.len() >= 6, "Invalid MIDI header");
    let format = u16::from_be_bytes(header[0..2].try_into()?);
    let count = u16::from_be_bytes(header[2..4].try_into()?);
    let ticks_per_beat = u16::from_be_bytes(header[4..6].try_into()?);
    ensure!(format <= 1 && (1..=MAX_TRACKS as u16).contains(&count) && (1..0x8000).contains(&ticks_per_beat),
        "Unsupported MIDI timing or track count");
    let mut midi = Midi { ticks_per_beat, ticks: 0, tracks: Vec::new(), notes: Vec::new(),
        tempo: Vec::new(), meter: Vec::new(), truncated: false };
    let mut events = 0;
    for track in 0..count {
        let mut data = chunk(&mut bytes, b"MTrk")?;
        let mut tick = 0u64;
        let mut running = None;
        let mut name = format!("Track {}", track + 1);
        let mut held = BTreeMap::<(u8,u8),VecDeque<u64>>::new();
        while !data.is_empty() {
            events += 1;
            ensure!(events <= MAX_EVENTS, "MIDI event limit exceeded");
            tick = tick.checked_add(u64::from(variable(&mut data)?)).context("MIDI duration overflow")?;
            let next = *data.first().context("Missing MIDI event")?;
            let status = if next >= 128 { byte(&mut data)? } else { running.context("Missing running MIDI status")? };
            match status {
                0xff => {
                    let kind = byte(&mut data)?;
                    let size = variable(&mut data)? as usize;
                    let value = take(&mut data, size)?;
                    match (kind, value) {
                        (0x03, v) => name = String::from_utf8_lossy(&v[..v.len().min(120)]).chars().filter(|c| !c.is_control()).collect(),
                        (0x51, [a,b,c]) if midi.tempo.len() < 1024 => {
                            let tempo = u32::from_be_bytes([0,*a,*b,*c]);
                            if tempo > 0 { midi.tempo.push((tick,tempo)); }
                        }
                        (0x58, [beats,power,_,_]) if midi.meter.len() < 1024 && *beats > 0 && *power < 8 =>
                            midi.meter.push((tick,*beats,1 << *power)),
                        (0x2f, _) => break,
                        _ => {}
                    }
                }
                0xf0 | 0xf7 => {
                    running = None;
                    let size = variable(&mut data)? as usize;
                    take(&mut data, size)?;
                }
                0x80..=0xef => {
                    running = Some(status);
                    let kind = status & 0xf0;
                    let pitch = byte(&mut data)?;
                    let value = if matches!(kind, 0xc0 | 0xd0) { 0 } else { byte(&mut data)? };
                    ensure!(pitch < 128 && value < 128, "Invalid MIDI channel data");
                    if kind == 0x90 && value != 0 {
                        if events <= MAX_NOTES * 3 {
                            held.entry((status & 0x0f,pitch)).or_default().push_back(tick);
                        } else { midi.truncated = true; }
                    } else if matches!(kind, 0x80 | 0x90) {
                        if let Some(start) = held.get_mut(&(status & 0x0f,pitch)).and_then(VecDeque::pop_front) {
                            if midi.notes.len() < MAX_NOTES {
                                midi.notes.push(Note { track, pitch, start, length: tick.saturating_sub(start).max(1) });
                            } else { midi.truncated = true; }
                        }
                    }
                }
                _ => bail!("Unsupported MIDI event"),
            }
        }
        midi.ticks = midi.ticks.max(tick);
        midi.tracks.push(name);
    }
    midi.notes.sort_by_key(|n| (n.start,n.track,n.pitch));
    midi.tempo.sort_by_key(|p| p.0);
    midi.meter.sort_by_key(|p| p.0);
    Ok(midi)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_running_status_and_pairs_notes() {
        let track = [0,0x90,60,100, 0x83,0x60,60,0, 0,0xff,0x2f,0];
        let mut data = b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk".to_vec();
        data.extend((track.len() as u32).to_be_bytes());
        data.extend(track);
        let midi = super::parse(&data).unwrap();
        assert_eq!(midi.ticks_per_beat,480);
        assert_eq!(midi.notes.len(),1);
        assert_eq!(midi.notes[0].length,480);
        assert!(super::parse(&data[..data.len()-1]).is_err());
    }
}
