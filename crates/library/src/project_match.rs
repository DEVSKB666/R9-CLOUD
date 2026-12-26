//! Sounds that fit a project: its tempo (also at half and double time) and the
//! keys that mix with its key.

use crate::models::SearchQuery;
use rusqlite::types::Value;

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const DEFAULT_RANGE: f64 = 5.0;
const BPM: &str = "json_extract(s.payload,'$.bpm')";
/// A sound's key with flats written as sharps ("Eb minor" -> "D# minor").
const KEY: &str = "replace(replace(replace(replace(replace(json_extract(s.payload,'$.key'),'Db ','C# '),'Eb ','D# '),'Gb ','F# '),'Ab ','G# '),'Bb ','A# ')";

/// Keys that mix with `key` ("F minor"): itself, its relative major or minor, and
/// its neighbours a fifth up and down. Empty when the key is not understood.
pub fn compatible_keys(key: &str) -> Vec<String> {
    let mut parts = key.split_whitespace();
    let (Some(root), Some(mode)) = (parts.next(), parts.next()) else { return vec![] };
    let root = match root {
        "Db" => "C#",
        "Eb" => "D#",
        "Gb" => "F#",
        "Ab" => "G#",
        "Bb" => "A#",
        other => other,
    };
    let Some(at) = NOTES.iter().position(|n| *n == root) else { return vec![] };
    let (relative, other) = match mode {
        "minor" => (at + 3, "major"),
        "major" => (at + 9, "minor"),
        _ => return vec![],
    };
    let name = |i: usize, mode: &str| format!("{} {mode}", NOTES[i % 12]);
    vec![name(at, mode), name(relative, other), name(at + 7, mode), name(at + 5, mode)]
}

/// The project tempo and how far a sound may be from it.
fn tempo(query: &SearchQuery) -> Option<(f64, f64)> {
    let bpm = query.match_bpm.filter(|v| (10.0..=522.0).contains(v))?;
    let range = query.match_range.filter(|v| v.is_finite()).unwrap_or(DEFAULT_RANGE).clamp(0.0, 30.0);
    Some((bpm, range))
}

/// The conditions that keep the sounds that fit.
pub(crate) fn conditions(query: &SearchQuery, conditions: &mut Vec<String>, values: &mut Vec<Value>) {
    // One-shots have no tempo of their own, so asking for them skips this part.
    if let Some((bpm, range)) = tempo(query).filter(|_| query.kind.as_deref() != Some("One-shot")) {
        // How a sound's own tempo relates to the project's: 70 fits 140, and 280 does.
        let speeds: &[f64] = if query.match_half_double { &[1.0, 0.5, 2.0] } else { &[1.0] };
        conditions.push(format!("({})", vec![format!("{BPM} BETWEEN ? AND ?"); speeds.len()].join(" OR ")));
        for speed in speeds {
            values.push(Value::Real((bpm - range) * speed));
            values.push(Value::Real((bpm + range) * speed));
        }
    }
    let keys = query.match_key.as_deref().map(compatible_keys).unwrap_or_default();
    if !keys.is_empty() {
        // A sound without a key, such as a drum loop, clashes with nothing.
        conditions.push(format!("(COALESCE(json_extract(s.payload,'$.key'),'')='' OR {KEY} IN ({}))", vec!["?"; keys.len()].join(",")));
        values.extend(keys.into_iter().map(Value::Text));
    }
}

/// Closest tempo first. The numbers are checked floats, so they are safe in SQL.
pub(crate) fn closest_first(query: &SearchQuery) -> Option<String> {
    let (bpm, _) = tempo(query)?;
    let distance = if query.match_half_double {
        format!("min(abs({BPM}-{bpm:.3}),abs({BPM}*2-{bpm:.3}),abs({BPM}/2.0-{bpm:.3}))")
    } else {
        format!("abs({BPM}-{bpm:.3})")
    };
    Some(format!("COALESCE({distance},9999),json_extract(s.payload,'$.createdAt') DESC,s.id"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_mix_are_the_relative_and_the_fifths() {
        assert_eq!(compatible_keys("A minor"), ["A minor", "C major", "E minor", "D minor"]);
        assert_eq!(compatible_keys("C major"), ["C major", "A minor", "G major", "F major"]);
        assert_eq!(compatible_keys("Eb minor"), ["D# minor", "F# major", "A# minor", "G# minor"]);
        for odd in ["", "H minor", "C", "C dorian"] {
            assert!(compatible_keys(odd).is_empty(), "{odd}");
        }
    }
}
