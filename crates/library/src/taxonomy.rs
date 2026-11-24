//! Conservative metadata classification. No acoustic genre claims from short one-shots.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decision {
    pub value: Option<String>,
    pub status: String,
    pub evidence: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Classification {
    pub version: u32,
    pub genre: Decision,
    pub instrument: Decision,
    pub needs_review: bool,
}
pub fn words(value: &str) -> String {
    let mut out = String::from(" ");
    let mut previous = ' ';
    for c in value.chars() {
        if c.is_uppercase() && previous.is_lowercase() {
            out.push(' ')
        }
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if c == '&' {
            out.push_str(" and ")
        } else {
            out.push(' ')
        }
        previous = c;
    }
    format!(" {} ", out.split_whitespace().collect::<Vec<_>>().join(" "))
}
fn has(text: &str, phrase: &str) -> bool {
    text.contains(&format!(" {phrase} "))
}
fn decision(mut matches: BTreeMap<String, Vec<String>>) -> Decision {
    for (specific, parent) in [
        ("Future House","House"),("Bass House","House"),("Melodic Techno","Techno"),("Progressive Trance","Trance"),("K-Pop","Pop"),("J-Pop","Pop"),("Thai Pop","Pop"),("Soul Trap","Trap"),("Soul Trap","Soul"),
        ("Afro House", "House"),
        ("Deep House", "House"),
        ("Tech House", "House"),
        ("Progressive House", "House"),
        ("Future Bass", "Bass"),
        ("Synth Pop", "Pop"),
    ] {
        if matches.contains_key(specific) {
            matches.remove(parent);
        }
    }
    let evidence = matches.values().flatten().cloned().collect();
    Decision {
        value: if matches.len() == 1 {
            matches.keys().next().cloned()
        } else {
            None
        },
        status: match matches.len() {
            0 => "unclassified",
            1 => "metadata",
            _ => "conflicting",
        }
        .into(),
        evidence,
    }
}
pub fn classify(path: &str) -> Classification {
    let parts = path
        .split('/')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let mut genres: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for part in &parts {
        let text = words(part);
        for (label, aliases) in [
            ("Future Bass",vec!["future bass"]),("Future House",vec!["future house"]),("Bass House",vec!["bass house"]),("Melodic Techno",vec!["melodic techno"]),("Progressive Trance",vec!["progressive trance"]),("Hardstyle",vec!["hardstyle"]),("Drill",vec!["drill"]),("EDM",vec!["edm","big room"]),("Rock",vec!["rock"]),("Metal",vec!["metal"]),("Punk",vec!["punk"]),("Jazz",vec!["jazz"]),("Blues",vec!["blues"]),("Soul",vec!["soul"]),("R&B",vec!["r and b","rnb"]),("Reggae",vec!["reggae"]),("Dancehall",vec!["dancehall"]),("Latin",vec!["latin"]),("Afrobeats",vec!["afrobeats"]),("Cinematic",vec!["cinematic","film score"]),("Orchestral",vec!["orchestral"]),("World",vec!["world"]),("K-Pop",vec!["k pop","kpop"]),("J-Pop",vec!["j pop","jpop"]),("Thai Pop",vec!["thai pop","t pop"]),("Downtempo",vec!["downtempo"]),("Experimental",vec!["experimental"]),("Breakbeat",vec!["breakbeat"]),("Jungle",vec!["jungle"]),("Phonk",vec!["phonk"]),("Soul Trap",vec!["trap soul"]),
            ("Afro House", vec!["afro house", "afrohouse"]),
            ("Deep House", vec!["deep house", "deephouse"]),
            ("Tech House", vec!["tech house", "techhouse"]),
            ("Progressive House", vec!["progressive house"]),
            ("Hip Hop", vec!["hip hop", "hiphop"]),
            ("Drum & Bass", vec!["drum and bass", "drum n bass", "dnb"]),
            ("Techno", vec!["techno"]),
            ("House", vec!["house"]),
            ("Trap", vec!["trap"]),
            ("Ambient", vec!["ambient"]),
            ("Synthwave", vec!["synthwave"]),
            ("Synth Pop", vec!["synth pop"]),
            ("Pop", vec!["pop"]),
            ("Dubstep", vec!["dubstep"]),
            ("Trance", vec!["trance"]),
            ("Disco", vec!["disco"]),
            ("Funk", vec!["funk"]),
            ("Reggaeton", vec!["reggaeton"]),
            ("Garage", vec!["uk garage"]),
            ("Lo-fi", vec!["lo fi", "lofi"]),
        ] {
            if aliases.iter().any(|a| has(&text, a)) {
                genres.entry(label.into()).or_default().push((*part).into());
            }
        }
    }
    let mut instruments: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // A producer/genre/pack title is not instrument evidence. Use the file and exact category folders.
    for (index, part) in parts.iter().enumerate().rev() {
        let text = words(part);
        if has(&text, "drum and bass") || has(&text, "drum n bass") {
            continue;
        }
        let file = index + 1 == parts.len();
        let mut folder = text
            .trim()
            .trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
        for suffix in [
            " one shots",
            " one shot",
            " loops",
            " loop",
            " samples",
            " sample",
            " wav",
            " hits",
        ] {
            if let Some(value) = folder.strip_suffix(suffix) {
                folder = value;
            }
        }

        for (label, aliases) in [
            (
                "Drums",
                vec![
                    "drum", "drums", "kick", "kicks", "snare", "snares", "clap", "claps", "hihat",
                    "hi hat", "tom", "toms", "cymbal",
                ],
            ),
            ("Bass", vec!["bass", "basses"]),
            (
                "Keys",
                vec!["piano", "pianos", "keys", "keyboard", "chord", "chords"],
            ),
            ("Guitar", vec!["guitar", "guitars"]),
            ("Vocals", vec!["vocal", "vocals", "vox"]),
            (
                "Percussion",
                vec![
                    "percussion",
                    "perc",
                    "shaker",
                    "conga",
                    "bongo",
                    "tambourine",
                ],
            ),
            (
                "Synth",
                vec![
                    "synth", "synths", "pad", "pads", "lead", "leads", "arp", "arpeggio",
                ],
            ),
            (
                "FX",
                vec!["fx", "sfx", "riser", "risers", "foley", "impact", "impacts"],
            ),
        ] {
            if aliases.iter().any(|alias| {
                if file {
                    has(&text, alias)
                } else {
                    folder == *alias
                }
            }) {
                instruments
                    .entry(label.into())
                    .or_default()
                    .push((*part).into());
            }
        }
        if !file && !instruments.is_empty() {
            break;
        }
    }
    let genre = decision(genres);
    let instrument = decision(instruments);
    let needs_review = genre.status == "conflicting" || instrument.status == "conflicting";
    Classification {
        version: 1,
        genre,
        instrument,
        needs_review,
    }
}
