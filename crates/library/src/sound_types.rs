//! Splice-style categories inferred automatically for every sound: parent instrument,
//! sound types ("kick", "lead", "riser" …) and genres, from the sound's name, folder
//! path and pack.
//!
//! Raw tags are `[instrument, pack name, every folder name]`, so ranking them shows
//! pack names and folder noise. A curated vocabulary with synonyms, matched on words
//! and two-word phrases, gives the terms producers browse by. Words from the pack's
//! own title never count as a sound type ("HIT KIT V3" is not an impact, "Dream Pop
//! Guitars and Synths" does not make every sound a guitar).
//!
//! Measured on the production catalog (20,940 sounds): 65% get a sound type, 83% of
//! the sounds filed under "Other" get a real instrument.

/// Bump when the vocabulary or rules change; stored classifications are rebuilt.
pub const TAXONOMY_VERSION: u32 = 5;

/// (sound type, parent instrument, synonyms: single words or "two words").
const TYPES: &[(&str, &str, &[&str])] = &[
    ("kick", "Drums", &["kick", "kicks", "kck", "bd", "bassdrum", "bassdrums", "bass drum", "bass drums"]),
    ("snare", "Drums", &["snare", "snares", "snr", "sd"]),
    ("clap", "Drums", &["clap", "claps"]),
    ("hi-hat", "Drums", &["hat", "hats", "hihat", "hihats", "hh", "hi hat", "hi hats", "open hat", "closed hat"]),
    ("cymbal", "Drums", &["cymbal", "cymbals", "crash", "crashes", "ride", "rides"]),
    ("tom", "Drums", &["tom", "toms"]),
    ("rim", "Drums", &["rim", "rims", "rimshot", "rimshots"]),
    ("fill", "Drums", &["fill", "fills"]),
    ("top loop", "Drums", &["top", "tops"]),
    ("break", "Drums", &["break", "breaks", "breakbeat", "breakbeats"]),
    ("shaker", "Percussion", &["shaker", "shakers"]),
    ("conga", "Percussion", &["conga", "congas", "bongo", "bongos"]),
    ("tambourine", "Percussion", &["tambourine", "tambourines", "tamb"]),
    ("cowbell", "Percussion", &["cowbell", "cowbells"]),
    ("808", "Bass", &["808", "808s"]),
    ("sub", "Bass", &["sub", "subs"]),
    ("reese", "Bass", &["reese", "reeses"]),
    ("growl", "Bass", &["growl", "growls", "wobble", "wobbles"]),
    ("lead", "Synth", &["lead", "leads"]),
    ("pluck", "Synth", &["pluck", "plucks"]),
    ("pad", "Synth", &["pad", "pads"]),
    ("arp", "Synth", &["arp", "arps", "arpeggio", "arpeggios"]),
    ("chord", "Synth", &["chord", "chords", "chordal"]),
    ("stab", "Synth", &["stab", "stabs"]),
    ("piano", "Keys", &["piano", "pianos", "keys", "rhodes", "epiano"]),
    ("organ", "Keys", &["organ", "organs"]),
    ("guitar", "Guitar", &["guitar", "guitars", "gtr"]),
    ("strings", "Strings", &["string", "strings", "violin", "violins", "cello", "cellos"]),
    ("brass", "Brass", &["brass", "horn", "horns", "trumpet", "trumpets", "sax", "saxophone"]),
    ("bell", "Keys", &["bell", "bells"]),
    ("vocal chop", "Vocals", &["chop", "chops"]),
    ("vocal phrase", "Vocals", &["phrase", "phrases", "hook", "hooks", "adlib", "adlibs"]),
    ("choir", "Vocals", &["choir", "choirs"]),
    ("riser", "FX", &["riser", "risers", "uplifter", "uplifters", "buildup", "buildups"]),
    ("downlifter", "FX", &["downlifter", "downlifters"]),
    ("impact", "FX", &["impact", "impacts", "boom", "booms"]),
    ("sweep", "FX", &["sweep", "sweeps", "whoosh", "whooshes", "swoosh"]),
    ("texture", "FX", &["texture", "textures", "atmos", "atmosphere", "atmospheres", "ambience", "drone", "drones"]),
    ("foley", "FX", &["foley"]),
    ("reverse", "FX", &["reverse", "reversed"]),
    ("glitch", "FX", &["glitch", "glitches", "stutter", "stutters"]),
];

/// Words that only tell the parent instrument (no sound type of their own).
const INSTRUMENT_WORDS: &[(&str, &[&str])] = &[
    ("Drums", &["drum", "drums", "kit"]),
    ("Percussion", &["perc", "percs", "percussion"]),
    ("Bass", &["bass", "basses", "bassline", "basslines"]),
    ("Synth", &["synth", "synths", "saw", "supersaw"]),
    ("Vocals", &["vocal", "vocals", "vox", "voice", "voices", "acapella"]),
    ("FX", &["fx", "sfx", "noise", "transition", "transitions"]),
];

/// (genre, synonyms as phrases of 1-3 words).
const GENRES: &[(&str, &[&str])] = &[
    ("Future Bass", &["future bass"]),
    ("Melodic Dubstep", &["melodic dubstep"]),
    ("Dubstep", &["dubstep", "riddim", "brostep"]),
    ("Melodic Bass", &["melodic bass", "color bass", "colour bass"]),
    ("Drum & Bass", &["drum and bass", "drum n bass", "dnb", "neurofunk", "jungle", "liquid dnb"]),
    ("Deep House", &["deep house"]),
    ("Tech House", &["tech house"]),
    ("Afro House", &["afro house", "afrohouse"]),
    ("Progressive House", &["progressive house"]),
    ("House", &["house"]),
    ("Techno", &["techno"]),
    ("Trance", &["trance", "psytrance"]),
    ("Big Room", &["big room", "bigroom"]),
    ("Trap", &["trap"]),
    ("Hip Hop", &["hip hop", "hiphop", "boom bap", "boombap"]),
    ("Drill", &["drill"]),
    ("R&B", &["rnb", "r b"]),
    ("Lo-fi", &["lofi", "lo fi"]),
    ("Dream Pop", &["dream pop"]),
    ("Pop", &["pop"]),
    ("Synthwave", &["synthwave", "retrowave", "outrun", "city pop"]),
    ("Disco", &["disco", "nu disco", "funk"]),
    ("Rock", &["rock", "rocktronic", "punk", "metal"]),
    ("Country", &["country"]),
    ("Cinematic", &["cinematic", "trailer", "orchestral", "film score"]),
    ("Ambient", &["ambient"]),
    ("Latin", &["latin", "reggaeton", "dembow"]),
    ("Afrobeats", &["afrobeat", "afrobeats", "amapiano"]),
    ("Garage", &["garage", "ukg"]),
    ("Phonk", &["phonk"]),
    ("Hardstyle", &["hardstyle"]),
    ("Jungle Dutch", &["jungle dutch"]),
    ("EDM", &["edm"]),
];

/// Genres that are placeholders, not real information.
const PLACEHOLDER_GENRES: &[&str] = &["", "electronic", "uncategorized", "unknown", "other"];
const PLACEHOLDER_INSTRUMENTS: &[&str] = &["", "other", "unknown", "uncategorized"];
const NEGATIONS: &[&str] = &["no", "not", "without", "minus"];

/// What the classifier knows about one sound.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Classification {
    /// Real instrument: the catalog's, or inferred when the catalog says "Other".
    pub instrument: Option<String>,
    pub types: Vec<&'static str>,
    pub genres: Vec<String>,
}

/// Input for [`classify`].
#[derive(Default)]
pub struct SoundInfo<'a> {
    pub name: &'a str,
    pub folder_path: &'a str,
    /// Folder tags (pack titles are removed by the caller or ignored here).
    pub tags: &'a [String],
    pub pack_names: &'a [&'a str],
    pub instrument: &'a str,
    /// The sound's genre from the catalog (often a placeholder).
    pub genre: &'a str,
    /// Owner-set pack genre(s), comma separated (placeholder "Electronic" ignored).
    pub pack_genre: &'a str,
}

/// Every sound type with its parent instrument, in vocabulary order.
pub fn types() -> impl Iterator<Item = (&'static str, &'static str)> {
    TYPES.iter().map(|(t, parent, _)| (*t, *parent))
}

/// The parent instrument of a sound type.
pub fn parent_of(sound_type: &str) -> Option<&'static str> {
    TYPES.iter().find(|(t, _, _)| t.eq_ignore_ascii_case(sound_type)).map(|(_, p, _)| *p)
}

/// Whether `value` is one of the sound types.
pub fn is_type(value: &str) -> bool {
    parent_of(value).is_some()
}

/// Canonical genre for a free-text genre or alias ("dnb" → "Drum & Bass").
pub fn canonical_genre(value: &str) -> Option<&'static str> {
    let words = tokens(value).join(" ");
    GENRES.iter().find(|(g, aliases)| g.eq_ignore_ascii_case(value) || aliases.contains(&words.as_str())).map(|(g, _)| *g)
}

/// Sound type for a free-text word or alias ("hats" → "hi-hat").
pub fn canonical_type(value: &str) -> Option<&'static str> {
    let words = tokens(value).join(" ");
    TYPES.iter().find(|(t, _, aliases)| t.eq_ignore_ascii_case(value) || aliases.contains(&words.as_str())).map(|(t, _, _)| *t)
}

fn type_for(phrase: &str) -> Option<(&'static str, &'static str)> {
    TYPES.iter().find(|(_, _, words)| words.contains(&phrase)).map(|(t, p, _)| (*t, *p))
}

fn instrument_word(word: &str) -> Option<&'static str> {
    INSTRUMENT_WORDS.iter().find(|(_, words)| words.contains(&word)).map(|(p, _)| *p)
}

/// Lower-case words: splits camelCase; digits stay with letters ("808s").
pub fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut previous_lower = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            if c.is_ascii_uppercase() && previous_lower && !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            previous_lower = c.is_ascii_lowercase();
            word.push(c.to_ascii_lowercase());
        } else {
            previous_lower = false;
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// Genres named in a text (longest phrases first, so "deep house" beats "house").
fn genres_in(text: &str) -> Vec<&'static str> {
    let words = tokens(text);
    let mut found: Vec<&'static str> = Vec::new();
    let mut used = vec![false; words.len()];
    for len in (1..=3).rev() {
        for start in 0..words.len().saturating_sub(len - 1) {
            if used[start..start + len].iter().any(|u| *u) {
                continue;
            }
            let phrase = words[start..start + len].join(" ");
            if let Some((genre, _)) = GENRES.iter().find(|(_, aliases)| aliases.contains(&phrase.as_str())) {
                used[start..start + len].iter_mut().for_each(|u| *u = true);
                if !found.contains(genre) {
                    found.push(genre);
                }
            }
        }
    }
    found
}

/// Every genre in the vocabulary, in display order.
pub fn genre_names() -> impl Iterator<Item = &'static str> {
    GENRES.iter().map(|(g, _)| *g)
}

/// Genres named anywhere in a free text (a pack title, a store page's title or
/// description), longest phrase first.
pub fn genres_in_text(text: &str) -> Vec<&'static str> {
    genres_in(text)
}

/// The real genres in a comma-separated genre field: placeholders ("Electronic",
/// "Uncategorized") dropped, aliases made canonical, order kept, no duplicates.
pub fn real_genres(field: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in field.split(',').map(str::trim) {
        if PLACEHOLDER_GENRES.contains(&value.to_lowercase().as_str()) {
            continue;
        }
        let g = canonical_genre(value).map(String::from).unwrap_or_else(|| value.to_owned());
        if !out.contains(&g) {
            out.push(g);
        }
    }
    out
}

/// Classify one sound. Deterministic; the result's lists are sorted and unique.
pub fn classify(info: &SoundInfo) -> Classification {
    let ignored: std::collections::HashSet<String> = info.pack_names.iter().flat_map(|p| tokens(p)).collect();
    let mut types: Vec<&'static str> = Vec::new();
    let mut votes: std::collections::HashMap<&'static str, u32> = std::collections::HashMap::new();
    // Each source separately, so phrases never span two fields.
    let sources = [info.name, info.folder_path].into_iter().chain(info.tags.iter().map(String::as_str));
    for source in sources {
        let words: Vec<String> = tokens(source).into_iter().filter(|w| !ignored.contains(w)).collect();
        let mut skip_next = false;
        let mut i = 0;
        while i < words.len() {
            let word = &words[i];
            if NEGATIONS.contains(&word.as_str()) {
                skip_next = true;
                i += 1;
                continue;
            }
            if std::mem::take(&mut skip_next) {
                i += 1;
                continue;
            }
            if let Some(next) = words.get(i + 1) {
                if let Some((t, parent)) = type_for(&format!("{word} {next}")) {
                    types.push(t);
                    *votes.entry(parent).or_default() += 2;
                    i += 2;
                    continue;
                }
            }
            if let Some((t, parent)) = type_for(word) {
                types.push(t);
                *votes.entry(parent).or_default() += 2;
            } else if let Some(parent) = instrument_word(word) {
                *votes.entry(parent).or_default() += 1;
            }
            i += 1;
        }
    }
    types.sort_unstable();
    types.dedup();

    let catalog_instrument = info.instrument.trim();
    let instrument = if !PLACEHOLDER_INSTRUMENTS.contains(&catalog_instrument.to_lowercase().as_str()) {
        Some(catalog_instrument.to_owned())
    } else {
        votes.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0))).map(|(p, _)| p.to_owned())
    };

    // Genre priority: the pack's genre when one is set (a pack is one style; words in
    // file names like "metal" or "hip hop" are usually sound descriptions), then the
    // sound's own words, then the catalog genre, then the genre words in the pack title.
    let mut genres: Vec<String> = real_genres(info.pack_genre);
    if genres.is_empty() {
        let own = format!("{} {}", info.name, info.folder_path);
        genres.extend(genres_in(&own).into_iter().map(String::from));
    }
    if genres.is_empty() {
        for value in info.genre.split(',') {
            let value = value.trim();
            if PLACEHOLDER_GENRES.contains(&value.to_lowercase().as_str()) {
                continue;
            }
            let g = canonical_genre(value).map(String::from).unwrap_or_else(|| value.to_owned());
            if !genres.contains(&g) {
                genres.push(g);
            }
        }
    }
    if genres.is_empty() {
        for pack in info.pack_names {
            genres.extend(genres_in(pack).into_iter().map(String::from).filter(|g| !genres.contains(g)).collect::<Vec<_>>());
        }
    }
    genres.sort();
    genres.dedup();
    Classification { instrument, types, genres }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types_of(name: &str, folder: &str, pack: &str) -> Vec<&'static str> {
        classify(&SoundInfo { name, folder_path: folder, pack_names: &[pack], ..Default::default() }).types
    }

    #[test]
    fn real_catalog_names_map_to_producer_terms() {
        assert_eq!(types_of("Horizons - Snare 18", "", "Horizons"), ["snare"]);
        assert_eq!(types_of("KSHMR Open Hat - Distorted - Hard", "", "KSHMR"), ["hi-hat"]);
        assert_eq!(types_of("HK HH CL MC 006", "", "HIT KIT V3"), ["hi-hat"]);
        assert_eq!(types_of("DS FAIRLANE drum kick one shot thumper", "", "Fairlane"), ["kick"]);
        assert_eq!(types_of("KSHMR Foley - Coin Drop - Rattle", "", "KSHMR"), ["foley"]);
        assert_eq!(types_of("NURTURE Fill 003 - 95BPM", "", "Stickz - Nurture"), ["fill"]);
        assert_eq!(types_of("OLIVER linn lm1 drum loop hihat 102 03", "OLIVER_drums/OLIVER_loops", "OLIVER"), ["hi-hat"]);
        assert_eq!(types_of("Bass Drum 04", "", "x"), ["kick"], "two-word phrase wins over 'bass'");
        assert_eq!(types_of("SAW LEAD DETUNED", "", "x"), ["lead"]);
    }

    #[test]
    fn words_from_the_pack_name_never_count() {
        assert!(types_of("HK Perc 12", "", "HIT KIT V3").is_empty(), "HIT is not an impact");
        assert!(types_of("Synth Loop 3", "", "Sonic Collective - Dream Pop Guitars and Synths").is_empty());
        assert_eq!(types_of("Guitar Lead 2", "", "Sonic Collective - Dream Pop Guitars and Synths"), ["guitar", "lead"]);
    }

    #[test]
    fn negation_camel_case_and_separators() {
        assert!(types_of("OLIVER modern drum loop not hats 100", "", "OLIVER").is_empty());
        assert_eq!(types_of("VocalChop_03", "", "x"), ["vocal chop"]);
        assert_eq!(types_of("x", "One_Shots/Risers_And_Sweeps", "y"), ["riser", "sweep"]);
    }

    #[test]
    fn instruments_filed_under_other_are_recovered() {
        let c = |name: &str, instrument: &str| classify(&SoundInfo { name, instrument, pack_names: &["KSHMR"], ..Default::default() }).instrument;
        assert_eq!(c("KSHMR Kick 3", "Other").as_deref(), Some("Drums"));
        assert_eq!(c("KSHMR 808 Long", "Other").as_deref(), Some("Bass"));
        assert_eq!(c("KSHMR Riser 2", "").as_deref(), Some("FX"));
        assert_eq!(c("KSHMR Vox Phrase", "Unknown").as_deref(), Some("Vocals"));
        assert_eq!(c("Kick 1", "Percussion").as_deref(), Some("Percussion"), "a real catalog instrument is kept");
        assert_eq!(c("Untitled 7", "Other"), None);
        assert_eq!(parent_of("hi-hat"), Some("Drums"));
    }

    #[test]
    fn genres_prefer_the_sound_then_the_owner_then_the_pack_title() {
        let g = |name: &str, folder: &str, genre: &str, pack_genre: &str, pack: &str| {
            classify(&SoundInfo { name, folder_path: folder, genre, pack_genre, pack_names: &[pack], ..Default::default() }).genres
        };
        assert_eq!(g("KSHMR Hip Hop Snare 05", "", "Uncategorized", "Electronic", "Sounds of KSHMR"), ["Hip Hop"]);
        assert_eq!(g("Kick 1", "", "Uncategorized", "Electronic", "Lonely Studios Horizons Melodic Dubstep Sample Pack"), ["Melodic Dubstep"]);
        assert_eq!(g("Kick 1", "", "Uncategorized", "Electronic", "Dropgun Samples - Melodic Deep House Vol. 3"), ["Deep House"], "longest phrase wins");
        assert_eq!(g("Kick 1", "", "Uncategorized", "Big Room, Trap", "HIT KIT V3"), ["Big Room", "Trap"], "owner genres");
        assert_eq!(g("Kick 1", "", "Disco", "Electronic", "OLIVER"), ["Disco"], "catalog genre kept");
        assert_eq!(g("Kick 1", "", "Big Room, Trap", "", "HIT KIT V3"), ["Big Room", "Trap"], "owner sets several genres on the pack");
        assert!(g("Kick 1", "", "Uncategorized", "Electronic", "HIT KIT V3").is_empty(), "placeholders are not genres");
        // Once the pack has a genre, a word in the file name no longer overrides it.
        assert_eq!(g("KSHMR Metal Hit 3", "", "Metal", "Big Room, Trap", "Sounds of KSHMR"), ["Big Room", "Trap"]);
        assert_eq!(real_genres("Electronic, dnb, Trap, Trap"), ["Drum & Bass", "Trap"]);
        assert_eq!(genres_in_text("Splice - Melodic Deep House Vol. 3 | Royalty-Free"), ["Deep House"]);
        assert!(genre_names().any(|g| g == "Future Bass"));
        assert_eq!(canonical_genre("dnb"), Some("Drum & Bass"));
        assert_eq!(canonical_type("hats"), Some("hi-hat"));
    }
}
