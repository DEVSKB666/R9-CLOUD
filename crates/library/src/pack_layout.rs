//! Folder boundaries remain independent from sound categories and producer attribution.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackFolder {
    pub folder: String,
    pub name: String,
    pub basis: String,
    pub needs_review: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub version: u32,
    #[serde(default)]
    pub wrapper: String,
    #[serde(default)]
    pub series: String,
    pub folders: Vec<PackFolder>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesIdentity {
    pub key: String,
    pub name: String,
    pub product: String,
}
fn volume_name(value: &str) -> (String, Option<u32>) {
    let parts = value.split_whitespace().collect::<Vec<_>>();
    for (i, part) in parts.iter().enumerate() {
        let lower = part.to_ascii_lowercase();
        for prefix in ["volume", "vol"] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                let rest = rest.trim_start_matches('.');
                let (number, count) = if rest.is_empty() {
                    (parts.get(i + 1).and_then(|p| p.parse::<u32>().ok()), 2)
                } else {
                    (rest.parse::<u32>().ok(), 1)
                };
                if let Some(number) = number {
                    return (
                        parts
                            .iter()
                            .enumerate()
                            .filter(|(j, _)| *j < i || *j >= i + count)
                            .map(|(_, p)| *p)
                            .collect::<Vec<_>>()
                            .join(" "),
                        Some(number),
                    );
                }
            }
        }
    }
    (value.trim().to_owned(), None)
}
fn series_identity(title: &str) -> Option<SeriesIdentity> {
    let stem = title
        .rsplit_once('.')
        .filter(|(_, extension)| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "zip" | "rar" | "7z"
            )
        })
        .map(|(stem, _)| stem)
        .unwrap_or(title);
    let (brand, product) = [" - ", " – ", " — ", ": "]
        .iter()
        .find_map(|separator| stem.split_once(separator))?;
    let suffix = crate::taxonomy::words(&volume_name(product).0);
    let suffix = suffix.trim();
    if ![
        "snare",
        "kick",
        "clap",
        "hat",
        "cymbal",
        "tom",
        "drone",
        "arp",
        "melod",
        "build",
        "drop",
        "drum",
        "bass",
        "vocal",
        "synth",
        "loop",
        "one shot",
        "fx",
        "percussion",
        "preset",
        "guitar",
        "keys",
        "piano",
    ]
    .iter()
    .any(|word| suffix.starts_with(word))
    {
        return None;
    }
    let (brand, bvol) = volume_name(brand);
    let (product, pvol) = volume_name(product);
    if bvol.is_some() && pvol.is_some() && bvol != pvol {
        return None;
    }
    if brand.is_empty() || brand.split_whitespace().count() > 6 || product.is_empty() {
        return None;
    }
    let mut key = crate::taxonomy::words(&brand).trim().to_owned();
    if key.len() < 3 {
        return None;
    }
    let name = if let Some(volume) = bvol.or(pvol) {
        key.push_str(&format!(" vol {volume}"));
        format!("{brand} Vol. {volume}")
    } else {
        brand
    };
    Some(SeriesIdentity {
        key,
        name,
        product: product.into(),
    })
}
#[derive(Default)]
struct Node {
    direct: usize,
    children: BTreeMap<String, Node>,
}
fn content(path: &str) -> bool {
    crate::audio::validate_audio_extension(std::path::Path::new(path)).is_ok()
        || std::path::Path::new(path).extension().and_then(|v|v.to_str()).is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(),"fst"|"mid"|"midi"|"fxp"|"fxb"|"serumpreset"|"vstpreset"))
}
/// A folder that is a song project for a DAW, not a pack of its own.
fn daw_project(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.split('/').any(|p| p.ends_with(".logicx") || p.ends_with(".band") || p.ends_with(" project")) {
        return true;
    }
    let words = crate::taxonomy::words(name);
    [" logic pro ", " logic project ", " ableton project ", " fl studio project ", " project files ", " daw template ", " logic template "]
        .iter()
        .any(|m| words.contains(m))
}
fn genre_folder(name: &str) -> bool {
    let text = crate::taxonomy::words(name);
    let normalized = text.trim();
    if [
        "dnb",
        "hiphop",
        "afrohouse",
        "deephouse",
        "techhouse",
        "lofi",
    ]
    .contains(&normalized)
    {
        return true;
    }
    crate::taxonomy::classify(name)
        .genre
        .value
        .is_some_and(|v| crate::taxonomy::words(&v).trim() == normalized)
}
fn category(name: &str) -> bool {
    if genre_folder(name) {
        return true;
    }

    let text = crate::taxonomy::words(name);
    let raw = text.trim();
    let compact = raw.replace(' ', "");
    if [
        "16bit", "24bit", "32bit", "44 1khz", "48khz", "96khz", "mono", "stereo",
    ]
    .contains(&compact.as_str())
    {
        return true;
    }
    if raw
        .trim_end_matches(" bpm")
        .parse::<f64>()
        .is_ok_and(|v| (30.0..=300.0).contains(&v))
    {
        return true;
    }
    let s = raw.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
    [
        "audio",
        "samples",
        "sample",
        "sounds",
        "wav",
        "wave",
        "aiff",
        "flac",
        "mp3",
        "drums",
        "snare",
        "kick",
        "clap",
        "hat",
        "cymbal",
        "tom",
        "drone",
        "arp",
        "melod",
        "build",
        "drop",
        "drum",
        "bass",
        "basses",
        "synth",
        "synths",
        "keys",
        "guitar",
        "guitars",
        "vocals",
        "vocal",
        "percussion",
        "fx",
        "sfx",
        "loops",
        "loop",
        "one shots",
        "oneshots",
        "one shot",
        "oneshot",
        "hits",
        "stems",
        "midi",
        "presets",
        "chains",
        "mixer",
        "mixer presets",
        "channel presets",
        "fx chains",
        "effect chains",
        "construction kits",
        "melodic loops",
        "drum loops",
        "kick",
        "kicks",
        "snare",
        "snares",
        "claps",
        "hats",
        "hihats",
        "hi hats",
        "pads",
        "leads",
        "melodies",
        "bass loops",
        "synth loops",
        "melody loops",
        "top loops",
        "drum fills",
        "full loops",
        "wavs",
        "samples wav",
        "wav samples",
    ]
    .contains(&s)
}
fn container(name: &str) -> bool {
    if genre_folder(name) {
        return true;
    }

    let w = crate::taxonomy::words(name);
    [
        "samples",
        "sample packs",
        "packs",
        "collection",
        "bundle",
        "library",
        "audio",
        "wav",
        "wavs",
        "sounds",
    ]
    .contains(&w.trim())
}
fn split_container(name: &str, node: &Node) -> bool {
    container(name) && node.children.keys().any(|s| !category(s))
}
fn title_for(prefix: &str, title: &str) -> String {
    prefix
        .split('/')
        .rev()
        .find(|p| !p.is_empty() && !container(p))
        .unwrap_or(title)
        .into()
}
fn descend(node: &Node, prefix: &str, title: &str, folders: &mut Vec<PackFolder>) {
    if node.direct == 0 && node.children.len() > 1 && node.children.keys().all(|n| genre_folder(n))
    {
        // Genre directories are categories within a pack, not separate pack folders.
        // Keep the original entry paths so downstream classification still sees the genre.
        folders.push(PackFolder {
            folder: prefix.into(),
            name: title_for(prefix, title),
            basis: "genre-folders-within-pack".into(),
            needs_review: false,
        });
        return;
    }
    if node.children.is_empty()
        || node
            .children
            .iter()
            .all(|(name, child)| category(name) && !split_container(name, child))
    {
        folders.push(PackFolder {
            folder: prefix.into(),
            name: title_for(prefix, title),
            basis: if prefix.is_empty() {
                "archive-root"
            } else {
                "folder-boundary"
            }
            .into(),
            needs_review: prefix.is_empty(),
        });
        return;
    }
    // Loose content and explicit category folders stay in their original group, never moved into a sibling pack.
    if node.direct > 0
        || node
            .children
            .iter()
            .any(|(name, child)| category(name) && !split_container(name, child))
    {
        folders.push(PackFolder {
            folder: prefix.into(),
            name: title_for(prefix, title),
            basis: "mixed-layout".into(),
            needs_review: true,
        });
    }
    for (name, child) in &node.children {
        if category(name) && !split_container(name, child) {
            continue;
        }
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        descend(child, &path, title, folders);
    }
}
impl Layout {
    pub fn is_collection_folder(name: &str) -> bool {
        category(name) || container(name) || name.eq_ignore_ascii_case("R9 CLOUD Packs") || name.eq_ignore_ascii_case("SampleVault Packs")
    }

    pub fn detect<'a>(title: &str, paths: impl IntoIterator<Item = &'a str>) -> Self {
        let mut root = Node::default();
        let mut top_level = None::<String>;
        let mut has_root_content = false;
        let mut has_other_top_level = false;
        for path in paths {
            if !content(path) {
                continue;
            }
            let parts = path.split('/').collect::<Vec<_>>();
            if parts.len() == 1 {
                has_root_content = true;
            }
            if let Some(first) = parts.first() {
                match &top_level {
                    None => top_level = Some((*first).to_owned()),
                    Some(current) if current != first => has_other_top_level = true,
                    _ => {}
                }
            }
            let mut node = &mut root;
            for part in parts.iter().take(parts.len() - 1) {
                node = node.children.entry((*part).into()).or_default();
            }
            node.direct += 1;
        }
        let _ = (top_level, has_root_content, has_other_top_level);
        let mut wrapper = String::new();
        let mut normalized = root;
        while normalized.direct == 0 && normalized.children.len() == 1 {
            let name = normalized.children.keys().next().unwrap().clone();
            let word = crate::taxonomy::words(&name);
            if category(&name)
                && !["wav", "wavs", "audio", "samples", "sounds", "aiff", "flac"]
                    .contains(&word.trim())
            {
                break;
            }
            if !wrapper.is_empty() {
                wrapper.push('/');
            }
            wrapper.push_str(&name);
            normalized = normalized.children.remove(&name).unwrap();
        }
        let mut folders = Vec::new();
        let group_title = if wrapper.is_empty() || category(&wrapper) || container(&wrapper) {
            title
        } else {
            wrapper.rsplit('/').next().unwrap_or(title)
        };
        descend(&normalized, "", group_title, &mut folders);
        if folders.len() > 1 {
            let prefixes = folders
                .iter()
                .map(|g| {
                    [" - ", " – ", " — "]
                        .iter()
                        .find_map(|sep| g.name.split_once(sep).map(|(p, _)| p.trim().to_owned()))
                })
                .collect::<Vec<_>>();
            let common = prefixes.first().and_then(|p| p.clone()).filter(|p| {
                p.len() >= 3
                    && prefixes.iter().all(|v| {
                        v.as_ref()
                            .is_some_and(|v| crate::taxonomy::words(v) == crate::taxonomy::words(p))
                    })
            });
            let title_words = crate::taxonomy::words(title);
            let volumes = folders
                .iter()
                .filter_map(|g| volume_name(&g.name).1)
                .collect::<std::collections::BTreeSet<_>>();
            let bundle = [" bundle ", " collection ", " all packs ", " sample packs "]
                .iter()
                .any(|p| title_words.contains(p))
                || volumes.len() > 1
                || folders
                    .iter()
                    .any(|g| folders.iter().filter(|v| v.name == g.name).count() > 1);
            // Song projects for a DAW ("Unfold - LOGIC PRO X", "Mother - LOGIC
            // PRO X", a ".logicx" bundle) are one product: the top folder.
            let suffixes = folders
                .iter()
                .map(|g| {
                    [" - ", " – ", " — "]
                        .iter()
                        .find_map(|sep| g.name.rsplit_once(sep).map(|(_, s)| crate::taxonomy::words(s)))
                })
                .collect::<Vec<_>>();
            let common_suffix = suffixes.first().cloned().flatten().filter(|s| {
                s.trim().len() >= 3 && suffixes.iter().all(|v| v.as_deref() == Some(s.as_str()))
            });
            let projects = folders.iter().all(|g| daw_project(&g.folder) || daw_project(&g.name));
            if common_suffix.is_some() || projects {
                folders = vec![PackFolder {
                    folder: String::new(),
                    name: group_title.to_owned(),
                    basis: "daw-projects".into(),
                    needs_review: false,
                }];
            } else if common.is_some() || !bundle {
                folders = vec![PackFolder {
                    folder: String::new(),
                    name: common.unwrap_or_else(|| group_title.to_owned()),
                    basis: "archive-subfolders".into(),
                    needs_review: false,
                }];
            }
        }
        let series = series_identity(title)
            .map(|identity| identity.key)
            .unwrap_or_default();
        Self {
            version: 3,
            wrapper,
            series,
            folders,
        }
    }
    pub fn normalized_path<'a>(&self, path: &'a str) -> &'a str {
        if self.wrapper.is_empty() {
            path
        } else {
            path.strip_prefix(&format!("{}/", self.wrapper))
                .unwrap_or(path)
        }
    }
    pub fn groups(&self) -> &[PackFolder] {
        &self.folders
    }
    pub fn group(&self, path: &str) -> Option<&PackFolder> {
        let path = self.normalized_path(path);
        self.folders
            .iter()
            .filter(|group| {
                group.folder.is_empty()
                    || path
                        .strip_prefix(&group.folder)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .max_by_key(|g| g.folder.len())
    }

    pub fn pack_title(&self, title: &str, path: &str) -> String {
        if self.folders.len() <= 1 {
            return title.to_owned();
        }
        let Some(group) = self.group(path) else {
            return title.to_owned();
        };
        if self.folders.iter().filter(|g| g.name == group.name).count() > 1 {
            format!(
                "{} ({})",
                group.name,
                group
                    .folder
                    .rsplit_once('/')
                    .map(|(p, _)| p)
                    .unwrap_or(&group.folder)
            )
        } else {
            group.name.clone()
        }
    }
    pub fn canonical(title: &str) -> SeriesIdentity {
        let name = title
            .rsplit_once('.')
            .filter(|(_, e)| matches!(e.to_ascii_lowercase().as_str(), "zip" | "rar" | "7z"))
            .map(|(n, _)| n)
            .unwrap_or(title)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        SeriesIdentity {
            key: crate::taxonomy::words(&name).trim().to_owned(),
            name,
            product: String::new(),
        }
    }

    pub fn series(title: &str) -> Option<SeriesIdentity> {
        series_identity(title)
    }
    pub fn categories(&self, path: &str) -> Vec<String> {
        let path = self.normalized_path(path);
        self.group(path)
            .map(|group| {
                let parts = path
                    .strip_prefix(&group.folder)
                    .unwrap_or(path)
                    .trim_matches('/')
                    .split('/')
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>();
                parts
                    .iter()
                    .take(parts.len().saturating_sub(1))
                    .map(|part| (*part).to_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
}
