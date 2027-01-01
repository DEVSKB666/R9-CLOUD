//! AI work across the catalog, all through the owner's 9router (`ai_router`).
//!
//! Every job follows the same rules as the pack genre lookup:
//! - it only fills what is empty, and never overwrites a team member's value
//!   (a row whose `updated_by` does not start with `auto:`);
//! - it records what it decided in a lookup row (`aiDescribe`, `aiArtist`,
//!   `aiSound`, `aiCover`), which Admin lists in Settings → AI and can undo;
//! - an answer that is not sure enough writes nothing, and the item waits
//!   14 days before the AI is asked again;
//! - each job has a switch in Settings → AI, and all of them share a daily limit.
use crate::{
    ai_router::{chat, router_error, task_ready},
    error::{ApiError, ApiResult},
    rbac::{perm, Perm, Staff},
    AppState,
};
use anyhow::Result;
use axum::{extract::State, http::StatusCode, Json};
use r9_cloud_library::sound_types;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

pub(crate) const AUTO_AI: &str = "auto:ai";
const RETRY_AFTER_MS: i64 = 14 * 86_400_000;
const MIN_CONFIDENCE: f64 = 0.6;
const ARTIST_CONFIDENCE: f64 = 0.75;
const COVER_CONFIDENCE: f64 = 0.8;
const SOUND_BATCH: usize = 40;
/// Lookup rows that stand for one AI decision each.
const RECORDS: &[&str] = &["genreLookup", "aiDescribe", "aiThai", "aiArtist", "aiSound", "aiCover"];

/// Stores, labels and sample-library brands, never an artist.
const NOT_ARTISTS: &[&str] = &[
    "splice", "loopmasters", "cymatics", "ghosthack", "black octopus", "prime loops", "producer loops", "sample magic", "function loops", "zenhiser",
    "vengeance", "samplephonics", "loopcloud", "native instruments", "adsr", "unknown", "various artists", "n a", "none", "sample pack", "samples",
];

// ------------------------------------------------------------------ helpers

/// The JSON object in a model reply (it may sit inside a code fence or prose).
pub(crate) fn json_in(content: &str) -> Option<Value> {
    let start = content.find('{')?;
    let end = content.rfind('}')?;
    serde_json::from_str(content.get(start..=end)?).ok()
}

fn confidence(v: &Value) -> f64 {
    v["confidence"].as_f64().unwrap_or(0.0)
}

fn clean(text: &str, max: usize) -> Option<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = !text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control) && !text.contains("http") && !text.contains('<');
    ok.then_some(text)
}

fn due(lookup: &Value, now: i64) -> bool {
    match lookup["state"].as_str() {
        None => true,
        Some("none") => lookup["at"].as_i64().is_none_or(|at| now - at > RETRY_AFTER_MS),
        _ => false,
    }
}

fn parse(raw: Option<String>) -> Value {
    raw.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or(Value::Null)
}

async fn record(s: &AppState, logical: &str, field: &str, value: Value) -> Result<()> {
    sqlx::query("INSERT INTO metadata_overrides(logical_key,field,value,updated_by,updated_at) VALUES($1,$2,$3,$4,$5) ON CONFLICT(logical_key,field) DO UPDATE SET value=excluded.value,updated_by=excluded.updated_by,updated_at=excluded.updated_at")
        .bind(logical)
        .bind(field)
        .bind(value.to_string())
        .bind(AUTO_AI)
        .bind(crate::routes::now())
        .execute(&s.db)
        .await?;
    Ok(())
}

fn announce(s: &AppState, job: &str) {
    s.events.publish_ephemeral("ai.updated", Perm::Read, json!({ "job": job }));
}

async fn sample_names(s: &AppState, pack: &str, limit: i64) -> Result<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT name FROM samples WHERE pack_id=$1 ORDER BY name LIMIT $2").bind(pack).bind(limit).fetch_all(&s.db).await?)
}

/// Published packs (no merge leftovers), newest first, with one lookup field.
async fn packs_with(s: &AppState, field: &str, extra: &str) -> Result<Vec<(String, String, String, Value)>> {
    let rows = sqlx::query(&format!(
        "SELECT p.id,p.title,p.genre,l.value AS lookup FROM packs p
         LEFT JOIN metadata_overrides l ON l.logical_key='pack:'||p.id AND l.field=$1
         WHERE p.status='published' AND NOT {leftover} {extra}
         AND EXISTS(SELECT 1 FROM samples x WHERE x.pack_id=p.id AND x.status='published')
         ORDER BY p.created_at DESC LIMIT 500",
        leftover = crate::pack_registry::LEFTOVER_PACK,
    ))
    .bind(field)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| (r.get("id"), r.get("title"), r.get("genre"), parse(r.try_get::<Option<String>, _>("lookup").ok().flatten())))
        .collect())
}

// ------------------------------------------------------------ descriptions

#[derive(Debug, PartialEq)]
pub(crate) struct Describe {
    pub description: String,
    pub tags: Vec<String>,
}

pub(crate) fn parse_describe(content: &str) -> Option<Describe> {
    let v = json_in(content)?;
    if confidence(&v) < MIN_CONFIDENCE {
        return None;
    }
    let description = clean(v["description"].as_str()?, 400)?;
    if description.chars().count() < 20 {
        return None;
    }
    let mut tags: Vec<String> = Vec::new();
    for tag in v["tags"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(Value::as_str) {
        let tag = tag.trim().to_lowercase();
        let fine = (2..=32).contains(&tag.chars().count()) && tag.chars().all(|c| c.is_alphanumeric() || " &-'+".contains(c));
        if fine && !tags.contains(&tag) && tags.len() < 8 {
            tags.push(tag);
        }
    }
    Some(Describe { description, tags })
}

pub(crate) async fn describe_next(s: &AppState, key: &str, model: &str) -> Result<bool> {
    let now = crate::routes::now();
    let Some((pack, title, genre, _)) = packs_with(s, "aiDescribe", "AND p.description=''").await?.into_iter().find(|p| due(&p.3, now)) else {
        return Ok(false);
    };
    let names = sample_names(s, &pack, 30).await?;
    let system = "You write short store descriptions for music sample packs used by producers. \
        Describe what the sounds are and what music they suit, from the pack title, its genre and its sound names. \
        Do not invent facts about artists, labels, prices or file counts. English, 1-2 sentences, at most 300 characters. \
        Add up to 8 lowercase tags (moods, instruments, styles). \
        Reply with JSON only: {\"description\": \"...\", \"tags\": [\"...\"], \"confidence\": 0.0-1.0}. \
        If the sounds give you too little to go on, reply {\"description\": \"\", \"tags\": [], \"confidence\": 0}.";
    let user = format!("Pack title: {title}\nGenre: {genre}\nSound names:\n{}", names.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n"));
    let content = chat(s, key, model, system, &user, 400).await?;
    let logical = format!("pack:{pack}");
    match parse_describe(&content) {
        Some(d) => {
            // A description a team member wrote in the meantime wins.
            let written = sqlx::query("UPDATE packs SET description=$1 WHERE id=$2 AND description=''").bind(&d.description).bind(&pack).execute(&s.db).await?.rows_affected() > 0;
            let state = if written { "found" } else { "admin" };
            record(s, &logical, "aiDescribe", json!({"state": state, "description": d.description, "tags": d.tags, "model": model, "at": now})).await?;
            announce(s, "descriptions");
        }
        None => record(s, &logical, "aiDescribe", json!({"state": "none", "at": now})).await?,
    }
    Ok(true)
}

// ------------------------------------------------------------ Thai text

/// Whether the text is already Thai (any character from the Thai block).
pub(crate) fn is_thai(text: &str) -> bool {
    text.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c))
}

pub(crate) fn parse_thai(content: &str) -> Option<String> {
    let v = json_in(content)?;
    let th = clean(v["th"].as_str()?, 700)?;
    (th.chars().count() >= 10 && is_thai(&th)).then_some(th)
}

/// A translation is due when there is none yet, when the description changed
/// since, or when an empty answer is old enough to try again.
pub(crate) fn translation_due(lookup: &Value, description: &str, now: i64) -> bool {
    match lookup["state"].as_str() {
        None => true,
        _ if lookup["source"].as_str() != Some(description) => true,
        Some("none") => due(lookup, now),
        _ => false,
    }
}

/// Thai for a pack description, so the app reads naturally in Thai. The
/// English description stays as it is; the translation sits beside it.
pub(crate) async fn translate_next(s: &AppState, key: &str, model: &str) -> Result<bool> {
    let now = crate::routes::now();
    let rows = sqlx::query(&format!(
        "SELECT p.id,p.description,l.value AS lookup FROM packs p
         LEFT JOIN metadata_overrides l ON l.logical_key='pack:'||p.id AND l.field='aiThai'
         WHERE p.status='published' AND p.description<>'' AND p.id<>'{leftover}'
         AND EXISTS(SELECT 1 FROM samples x WHERE x.pack_id=p.id AND x.status='published')
         ORDER BY p.created_at DESC LIMIT 500",
        leftover = crate::pack_registry::LEFTOVER_PACK,
    ))
    .fetch_all(&s.db)
    .await?;
    let next = rows.iter().find_map(|r| {
        let description: String = r.get("description");
        let lookup = parse(r.try_get::<Option<String>, _>("lookup").ok().flatten());
        translation_due(&lookup, &description, now).then(|| (r.get::<String, _>("id"), description))
    });
    let Some((pack, description)) = next else { return Ok(false) };
    let logical = format!("pack:{pack}");
    if is_thai(&description) {
        record(s, &logical, "aiThai", json!({"state": "same", "source": description, "at": now})).await?;
        return Ok(true);
    }
    let system = "You translate short store descriptions of music sample packs from English into natural, friendly Thai for music producers. \
        Keep genre names, instrument and sound names, technical terms (BPM, loop, one-shot, kick, 808, synth, DAW) and any brand or artist name in English, as Thai producers say them. \
        Translate only; do not add or drop facts. Reply with JSON only: {\"th\": \"...\"}.";
    let content = chat(s, key, model, system, &description, 900).await?;
    match parse_thai(&content) {
        Some(th) => {
            record(s, &logical, "aiThai", json!({"state": "found", "th": th, "source": description, "model": model, "at": now})).await?;
            announce(s, "descriptions");
        }
        None => record(s, &logical, "aiThai", json!({"state": "none", "source": description, "at": now})).await?,
    }
    Ok(true)
}

// ----------------------------------------------------------------- artists

#[derive(Debug, PartialEq)]
pub(crate) struct ArtistGuess {
    pub name: String,
    pub tagline: String,
    pub style: String,
}

fn words(text: &str) -> String {
    r9_cloud_library::taxonomy::words(text).trim().to_owned()
}

pub(crate) fn parse_artist(content: &str, title: &str) -> Option<ArtistGuess> {
    let v = json_in(content)?;
    if confidence(&v) < ARTIST_CONFIDENCE {
        return None;
    }
    let name = clean(v["artist"].as_str()?, 60)?;
    let plain = words(&name);
    if plain.chars().count() < 2 || NOT_ARTISTS.iter().any(|n| plain == *n) || plain == words(title) {
        return None;
    }
    // The name must really be in the title: the AI reads it, it does not guess one.
    if !format!(" {} ", words(title)).contains(&format!(" {plain} ")) {
        return None;
    }
    let tagline = clean(v["tagline"].as_str().unwrap_or(""), 120).unwrap_or_default();
    let style = clean(v["style"].as_str().unwrap_or(""), 600).unwrap_or_default();
    Some(ArtistGuess { name, tagline, style })
}

pub(crate) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(60).collect()
}

/// Add the pack to the artist's page, or start an unpublished "inspired" draft.
async fn link_artist(s: &AppState, pack: &str, genre: &str, guess: &ArtistGuess) -> Result<(String, bool)> {
    let slug = slug(&guess.name);
    let now = crate::routes::now();
    if let Some(row) = sqlx::query("SELECT pack_ids FROM artists WHERE slug=$1").bind(&slug).fetch_optional(&s.db).await? {
        let mut ids: Vec<String> = serde_json::from_str(&row.get::<String, _>("pack_ids")).unwrap_or_default();
        if !ids.iter().any(|id| id == pack) && ids.len() < 50 {
            ids.push(pack.to_owned());
            sqlx::query("UPDATE artists SET pack_ids=$1,updated_at=$2 WHERE slug=$3").bind(json!(ids).to_string()).bind(now).bind(&slug).execute(&s.db).await?;
        }
        return Ok((slug, false));
    }
    let genres = r9_cloud_library::sound_types::real_genres(genre);
    sqlx::query("INSERT INTO artists(slug,name,kind,tagline,bio,genres,pack_ids,published,sort_order,updated_at) VALUES($1,$2,'inspired',$3,$4,$5,$6,0,0,$7)")
        .bind(&slug)
        .bind(&guess.name)
        .bind(&guess.tagline)
        .bind(&guess.style)
        .bind(json!(genres).to_string())
        .bind(json!([pack]).to_string())
        .bind(now)
        .execute(&s.db)
        .await?;
    Ok((slug, true))
}

pub(crate) async fn artists_next(s: &AppState, key: &str, model: &str) -> Result<bool> {
    let now = crate::routes::now();
    let Some((pack, title, genre, _)) = packs_with(s, "aiArtist", "").await?.into_iter().find(|p| due(&p.3, now)) else {
        return Ok(false);
    };
    let names = sample_names(s, &pack, 20).await?;
    let system = "You read music sample pack titles and say which artist (a producer, DJ or band) the pack is by, if the title names one. \
        Stores, labels and sample brands (Splice, Loopmasters, Cymatics, Black Octopus...) are NOT artists. \
        Only answer with a name that appears in the title. \
        Also write a tagline (at most 100 characters) and a style note (2-3 sentences) describing the musical style of THESE SOUNDS. \
        Never state facts about the artist's life, releases or collaborations. \
        Reply with JSON only: {\"artist\": \"Name\" or null, \"confidence\": 0.0-1.0, \"tagline\": \"...\", \"style\": \"...\"}.";
    let user = format!("Pack title: {title}\nGenre: {genre}\nSome sound names:\n{}", names.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n"));
    let content = chat(s, key, model, system, &user, 400).await?;
    let logical = format!("pack:{pack}");
    match parse_artist(&content, &title) {
        Some(guess) => {
            let (slug, created) = link_artist(s, &pack, &genre, &guess).await?;
            record(s, &logical, "aiArtist", json!({"state": "found", "artist": guess.name, "slug": slug, "created": created, "model": model, "at": now})).await?;
            announce(s, "artists");
        }
        None => record(s, &logical, "aiArtist", json!({"state": "none", "at": now})).await?,
    }
    Ok(true)
}

// ------------------------------------------------------------------ sounds

/// One sound type (from the vocabulary) per listed sound, or nothing when unsure.
pub(crate) fn parse_sounds(content: &str, count: usize) -> Vec<Option<&'static str>> {
    let mut out = vec![None; count];
    let Some(v) = json_in(content) else { return out };
    for item in v["items"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let Some(i) = item["i"].as_u64().map(|i| i as usize).filter(|i| *i < count) else { continue };
        if confidence(item) < MIN_CONFIDENCE {
            continue;
        }
        out[i] = item["type"].as_str().and_then(sound_types::canonical_type);
    }
    out
}

pub(crate) async fn sounds_next(s: &AppState, key: &str, model: &str) -> Result<bool> {
    // The instrument is a column too. Looking for it in the details read the
    // waveform of every sound, once a minute.
    let rows = sqlx::query(
        "SELECT a.logical_key,e.payload FROM samples s JOIN asset_registry a ON a.id=s.id JOIN asset_metadata_effective e ON e.asset_id=s.id
         WHERE s.instrument='Other' AND a.asset_kind='sample'
         AND NOT EXISTS(SELECT 1 FROM metadata_overrides o WHERE o.logical_key=a.logical_key AND o.field IN ('instrument','aiSound'))
         ORDER BY a.created_at DESC LIMIT 200",
    )
    .fetch_all(&s.db)
    .await?;
    let mut sounds: Vec<(String, Value)> = Vec::new();
    for row in rows {
        let logical: String = row.get("logical_key");
        if sounds.iter().any(|(l, _)| *l == logical) {
            continue;
        }
        sounds.push((logical, serde_json::from_str(&row.get::<String, _>("payload")).unwrap_or(Value::Null)));
        if sounds.len() == SOUND_BATCH {
            break;
        }
    }
    if sounds.is_empty() {
        return Ok(false);
    }
    let types = sound_types::types().map(|(t, _)| t).collect::<Vec<_>>().join(", ");
    let system = format!(
        "You sort music samples by what they sound like, from their names and folders. \
         For each numbered sound choose ONE type from this list: {types}. \
         Reply with JSON only: {{\"items\": [{{\"i\": 0, \"type\": \"kick\", \"confidence\": 0.0-1.0}}]}}. \
         Leave a sound out when you cannot tell."
    );
    let list = sounds
        .iter()
        .enumerate()
        .map(|(i, (_, p))| {
            let folder = p["archiveProvenance"]["entryPath"].as_str().map(str::to_owned).unwrap_or_else(|| p["tags"].as_array().map(|t| t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("/")).unwrap_or_default());
            format!("{i}. {} | folder: {folder} | pack: {} | bpm: {} | key: {}", p["name"].as_str().unwrap_or(""), p["pack"].as_str().unwrap_or(""), p["bpm"], p["key"].as_str().unwrap_or(""))
        })
        .collect::<Vec<_>>()
        .join("\n");
    let content = chat(s, key, model, &system, &list, 1500).await?;
    let picks = parse_sounds(&content, sounds.len());
    let now = crate::routes::now();
    let mut found = 0;
    for ((logical, payload), pick) in sounds.iter().zip(picks) {
        match pick.and_then(|t| sound_types::parent_of(t).map(|p| (t, p))) {
            Some((sound_type, instrument)) => {
                let mut tags: Vec<String> = payload["tags"].as_array().map(|t| t.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                if !tags.iter().any(|t| t.eq_ignore_ascii_case(sound_type)) {
                    tags.push(sound_type.to_owned());
                }
                tags.truncate(64);
                set_override(s, logical, "instrument", json!(instrument)).await?;
                set_override(s, logical, "tags", json!(tags)).await?;
                record(s, logical, "aiSound", json!({"state": "found", "type": sound_type, "instrument": instrument, "model": model, "at": now})).await?;
                found += 1;
            }
            None => record(s, logical, "aiSound", json!({"state": "none", "at": now})).await?,
        }
        resync_logical(s, logical).await?;
    }
    if found > 0 {
        announce(s, "sounds");
    }
    Ok(true)
}

/// Write an AI value unless a team member owns that field.
async fn set_override(s: &AppState, logical: &str, field: &str, value: Value) -> Result<bool> {
    let owner: Option<String> = sqlx::query_scalar("SELECT updated_by FROM metadata_overrides WHERE logical_key=$1 AND field=$2").bind(logical).bind(field).fetch_optional(&s.db).await?;
    if owner.is_some_and(|o| !o.starts_with("auto:")) {
        return Ok(false);
    }
    record(s, logical, field, value).await?;
    Ok(true)
}

async fn resync_logical(s: &AppState, logical: &str) -> Result<()> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM asset_registry WHERE logical_key=$1").bind(logical).fetch_all(&s.db).await?;
    for id in ids {
        crate::metadata::sync_asset(s, &id).await?;
    }
    Ok(())
}

// ------------------------------------------------------------------ covers

/// Which of several images is the pack's cover. `None` when unsure.
pub(crate) fn parse_pick(content: &str, count: usize, needed: f64) -> Option<usize> {
    let v = json_in(content)?;
    if confidence(&v) < needed {
        return None;
    }
    v["index"].as_u64().map(|i| i as usize).filter(|i| *i < count)
}

/// Drive artwork that ties on name: the AI chooses, from file names and folders.
async fn covers_next(s: &AppState, key: &str, model: &str) -> Result<bool> {
    let now = crate::routes::now();
    let packs = packs_with(
        s,
        "aiCover",
        "AND NOT EXISTS(SELECT 1 FROM metadata_overrides c WHERE c.logical_key='pack:'||p.id AND c.field='coverAssetId')
         AND NOT EXISTS(SELECT 1 FROM pack_web_covers w WHERE w.pack_id=p.id AND w.state IN ('verified','archive','drive'))",
    )
    .await?;
    for (pack, title, _, lookup) in packs.into_iter().filter(|p| due(&p.3, now)).take(50) {
        let _ = lookup;
        let Some(asset) = sqlx::query_scalar::<_, String>("SELECT id FROM asset_registry WHERE pack_id=$1 LIMIT 1").bind(&pack).fetch_optional(&s.db).await? else { continue };
        let ties = crate::covers::drive_ties(s, &asset).await?;
        let logical = format!("pack:{pack}");
        if ties.len() < 2 {
            record(s, &logical, "aiCover", json!({"state": "none", "reason": "no-tie", "at": now})).await?;
            continue;
        }
        let system = "You pick the front cover image of a music sample pack from its image files. \
            Prefer the main artwork of the whole pack over previews, banners, logos, waveforms or per-folder images. \
            Reply with JSON only: {\"index\": n, \"confidence\": 0.0-1.0}.";
        let user = format!("Pack title: {title}\nImages:\n{}", ties.iter().enumerate().map(|(i, (name, _))| format!("{i}. {name}")).collect::<Vec<_>>().join("\n"));
        let content = chat(s, key, model, system, &user, 60).await?;
        match parse_pick(&content, ties.len(), MIN_CONFIDENCE) {
            Some(i) => {
                let (name, cover) = &ties[i];
                crate::covers::select(s, AUTO_AI, &pack, true, Some(cover.clone())).await.map_err(|e| anyhow::anyhow!("{e:?}"))?;
                record(s, &logical, "aiCover", json!({"state": "found", "source": "drive", "image": name, "coverAssetId": cover, "model": model, "at": now})).await?;
                announce(s, "covers");
            }
            None => record(s, &logical, "aiCover", json!({"state": "none", "at": now})).await?,
        }
        return Ok(true);
    }
    Ok(false)
}

/// A better web search for a pack's cover than its bare title.
pub(crate) async fn cover_query(s: &AppState, key: &str, model: &str, title: &str) -> Option<String> {
    let system = "Write one Google Images query that finds the official front cover of this music sample pack \
        (on Splice, Loopmasters, the label's shop or Beatport). At most 12 words. Reply with JSON only: {\"query\": \"...\"}.";
    let content = chat(s, key, model, system, &format!("Pack title: {title}"), 80).await.ok()?;
    json_in(&content).and_then(|v| v["query"].as_str().and_then(|q| clean(q, 120)))
}

/// Which web result is the pack's real cover, when the AI is sure enough.
pub(crate) async fn pick_web_cover(s: &AppState, key: &str, model: &str, title: &str, results: &[(String, String)]) -> Option<usize> {
    let system = "You check Google Images results for the official front cover of a music sample pack. \
        Choose the result that is the pack's own cover art (not a different pack, a plugin, a banner or a collage). \
        Reply with JSON only: {\"index\": n, \"confidence\": 0.0-1.0}; use confidence 0 when none is the cover.";
    let list = results.iter().enumerate().map(|(i, (t, src))| format!("{i}. {t} ({src})")).collect::<Vec<_>>().join("\n");
    let content = chat(s, key, model, system, &format!("Pack title: {title}\nResults:\n{list}"), 60).await.ok()?;
    parse_pick(&content, results.len(), COVER_CONFIDENCE)
}

// ------------------------------------------------------------------ worker

async fn step(s: &AppState) -> Result<bool> {
    for task in ["covers", "descriptions", "artists", "sounds"] {
        let Some((key, model)) = task_ready(s, task).await? else { continue };
        let did = match task {
            "covers" => covers_next(s, &key, &model).await?,
            "descriptions" => describe_next(s, &key, &model).await? || translate_next(s, &key, &model).await?,
            "artists" => artists_next(s, &key, &model).await?,
            _ => sounds_next(s, &key, &model).await?,
        };
        if did {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Background: one AI job at a time, quickly while there is work.
pub fn start(s: AppState) {
    tokio::spawn(async move {
        use std::time::Duration;
        loop {
            match step(&s).await {
                Ok(true) => tokio::time::sleep(Duration::from_secs(15)).await,
                Ok(false) => tokio::time::sleep(Duration::from_secs(60)).await,
                Err(error) => {
                    tracing::warn!(%error, "AI job deferred");
                    tokio::time::sleep(Duration::from_secs(300)).await;
                }
            }
        }
    });
}

// ---------------------------------------------------------- search (app)

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchInput {
    text: String,
}

pub(crate) fn key_ok(key: &str) -> bool {
    let k = key.trim();
    let root = k.chars().next().is_some_and(|c| ('A'..='G').contains(&c));
    let rest = &k[k.chars().next().map(char::len_utf8).unwrap_or(0)..];
    let rest = rest.strip_prefix('#').or_else(|| rest.strip_prefix('b')).unwrap_or(rest).trim();
    root && ["", "m", "min", "minor", "maj", "major"].contains(&rest.to_lowercase().as_str())
}

/// The model's filters, kept to what the catalog understands.
pub(crate) fn parse_search(content: &str) -> Value {
    search_filters(&json_in(content).unwrap_or(Value::Null))
}

/// One set of filters from a model, kept to what the catalog understands.
pub(crate) fn search_filters(v: &Value) -> Value {
    let list = |field: &str, max: usize, canon: &dyn Fn(&str) -> Option<&'static str>| -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for item in v[field].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(Value::as_str) {
            if let Some(c) = canon(item) {
                if !out.contains(&c) && out.len() < max {
                    out.push(c);
                }
            }
        }
        out
    };
    let instruments: Vec<&'static str> = {
        let mut known: Vec<&'static str> = sound_types::types().map(|(_, p)| p).collect();
        known.dedup();
        list("instruments", 2, &|i| known.iter().copied().find(|k| k.eq_ignore_ascii_case(i.trim())))
    };
    let bpm = |f: &str| v[f].as_f64().filter(|n| (20.0..=400.0).contains(n)).map(|n| n.round() as i64);
    let (mut lo, mut hi) = (bpm("bpmMin"), bpm("bpmMax"));
    if let (Some(a), Some(b)) = (lo, hi) {
        if a > b {
            (lo, hi) = (Some(b), Some(a));
        }
    }
    json!({
        "genres": list("genres", 3, &sound_types::canonical_genre),
        "types": list("types", 4, &sound_types::canonical_type),
        "instruments": instruments,
        "bpmMin": lo,
        "bpmMax": hi,
        "key": v["key"].as_str().filter(|k| key_ok(k)).map(str::trim),
        "text": v["text"].as_str().and_then(|t| clean(t, 60)).unwrap_or_default(),
    })
}

type Limiter = governor::RateLimiter<String, governor::state::keyed::DashMapStateStore<String>, governor::clock::DefaultClock>;

fn limiter() -> &'static Limiter {
    static L: OnceLock<Limiter> = OnceLock::new();
    L.get_or_init(|| governor::RateLimiter::dashmap(governor::Quota::per_minute(std::num::NonZeroU32::new(30).unwrap())))
}

fn cache() -> &'static Mutex<HashMap<String, (i64, Value)>> {
    static C: OnceLock<Mutex<HashMap<String, (i64, Value)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// `POST /v1/ai/search`: a signed-in user's sentence, turned into catalog filters.
/// The AI key stays on the server; the app only ever sees the filters.
pub async fn search(State(s): State<AppState>, crate::auth::User(user): crate::auth::User, Json(input): Json<SearchInput>) -> ApiResult<Json<Value>> {
    let text = input.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(2..=200).contains(&text.chars().count()) || text.chars().any(char::is_control) {
        return Err(ApiError::bad("Describe the sound in 2-200 characters"));
    }
    if limiter().check_key(&user.sub).is_err() {
        return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "RATE_LIMITED", "Too many AI searches; try again in a minute".into()));
    }
    let cache_key = text.to_lowercase();
    let now = crate::routes::now();
    if let Some((at, filters)) = cache().lock().unwrap().get(&cache_key).cloned() {
        if now - at < 86_400_000 {
            return Ok(Json(json!({ "filters": filters, "cached": true })));
        }
    }
    let (key, model) = task_ready(&s, "search").await?.ok_or_else(|| ApiError(StatusCode::SERVICE_UNAVAILABLE, "AI_SEARCH_OFF", "AI search is not available right now".into()))?;
    let genres = sound_types::genre_names().collect::<Vec<_>>().join(", ");
    let types = sound_types::types().map(|(t, _)| t).collect::<Vec<_>>().join(", ");
    let system = format!(
        "You turn a music producer's request (Thai or English) into sample-library filters. \
         genres from: {genres}. types from: {types}. instruments from: Drums, Percussion, Bass, Synth, Keys, Guitar, Strings, Brass, Vocals, FX. \
         key like \"A minor\" or \"F#\". text = remaining mood or descriptive English words (at most 4). \
         Reply with JSON only: {{\"genres\": [], \"types\": [], \"instruments\": [], \"bpmMin\": null, \"bpmMax\": null, \"key\": null, \"text\": \"\"}}."
    );
    let content = chat(&s, &key, &model, &system, &text, 200).await.map_err(router_error)?;
    let filters = parse_search(&content);
    let mut cache = cache().lock().unwrap();
    if cache.len() > 2000 {
        cache.clear();
    }
    cache.insert(cache_key, (now, filters.clone()));
    Ok(Json(json!({ "filters": filters, "cached": false })))
}

/// Whether the app should offer AI search.
pub(crate) async fn search_available(s: &AppState) -> bool {
    matches!(task_ready(s, "search").await, Ok(Some(_)))
}

// -------------------------------------------------------------- activity

async fn label(s: &AppState, logical: &str, names: &mut HashMap<String, String>) -> Result<String> {
    if let Some(name) = names.get(logical) {
        return Ok(name.clone());
    }
    let name = if let Some(pack) = logical.strip_prefix("pack:") {
        sqlx::query_scalar::<_, String>("SELECT title FROM packs WHERE id=$1").bind(pack).fetch_optional(&s.db).await?.unwrap_or_default()
    } else {
        let payload: Option<String> = sqlx::query_scalar("SELECT e.payload FROM asset_registry a JOIN asset_metadata_effective e ON e.asset_id=a.id WHERE a.logical_key=$1 LIMIT 1").bind(logical).fetch_optional(&s.db).await?;
        parse(payload)["name"].as_str().unwrap_or_default().to_owned()
    };
    names.insert(logical.to_owned(), name.clone());
    Ok(name)
}

/// `GET /v1/admin/ai/activity`: what the AI decided lately, newest first.
pub async fn activity(State(s): State<AppState>, _: Staff<perm::Read>) -> ApiResult<Json<Value>> {
    let rows = sqlx::query("SELECT logical_key,field,value,updated_at FROM metadata_overrides WHERE updated_by=$1 AND field IN ('genreLookup','aiDescribe','aiThai','aiArtist','aiSound','aiCover') ORDER BY updated_at DESC LIMIT 1000")
        .bind(AUTO_AI)
        .fetch_all(&s.db)
        .await?;
    let mut counts: HashMap<String, i64> = HashMap::new();
    let mut items = Vec::new();
    let mut names = HashMap::new();
    for row in rows {
        let field: String = row.get("field");
        let value = parse(Some(row.get("value")));
        if value["state"] != "found" {
            continue;
        }
        *counts.entry(field.clone()).or_default() += 1;
        if items.len() >= 150 {
            continue;
        }
        let logical: String = row.get("logical_key");
        let detail = match field.as_str() {
            "genreLookup" => value["genres"].as_array().map(|g| g.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).unwrap_or_default(),
            "aiDescribe" => value["description"].as_str().unwrap_or_default().to_owned(),
            "aiThai" => value["th"].as_str().unwrap_or_default().to_owned(),
            "aiArtist" => format!("{}{}", value["artist"].as_str().unwrap_or_default(), if value["created"] == true { " (หน้าร่างใหม่)" } else { "" }),
            "aiSound" => format!("{} / {}", value["instrument"].as_str().unwrap_or_default(), value["type"].as_str().unwrap_or_default()),
            _ => value["image"].as_str().unwrap_or_default().to_owned(),
        };
        items.push(json!({
            "logicalKey": logical,
            "field": field,
            "title": label(&s, &logical, &mut names).await?,
            "detail": detail,
            "reason": value["reason"],
            "model": value["model"],
            "tags": value["tags"],
            "at": row.get::<i64, _>("updated_at"),
        }));
    }
    let settings = crate::admin_modules::setting(&s, "ai").await;
    Ok(Json(json!({
        "items": items,
        "counts": counts,
        "callsToday": crate::ai_router::calls_today(&s).await?,
        "dailyLimit": settings["dailyLimit"],
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecordInput {
    logical_key: String,
    field: String,
}

fn checked(input: &RecordInput) -> ApiResult<()> {
    if !RECORDS.contains(&input.field.as_str()) || input.logical_key.is_empty() || input.logical_key.len() > 400 {
        return Err(ApiError::bad("Unknown AI result"));
    }
    Ok(())
}

/// `POST /v1/admin/ai/activity/undo`: take back one AI result. It is not redone
/// until someone asks for it.
pub async fn undo(State(s): State<AppState>, Staff(actor, ..): Staff<perm::CatalogWrite>, Json(input): Json<RecordInput>) -> ApiResult<Json<Value>> {
    checked(&input)?;
    let logical = input.logical_key.as_str();
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM metadata_overrides WHERE logical_key=$1 AND field=$2 AND updated_by=$3").bind(logical).bind(&input.field).bind(AUTO_AI).fetch_optional(&s.db).await?;
    let value = parse(raw);
    if value["state"] != "found" {
        return Err(ApiError::not_found());
    }
    let now = crate::routes::now();
    let pack = logical.strip_prefix("pack:").unwrap_or_default();
    match input.field.as_str() {
        "genreLookup" => {
            crate::pack_genre::store(&s, pack, &[], AUTO_AI, json!({"state": "undone", "at": now})).await?;
            crate::pack_genre::spawn_resync(&s, pack);
        }
        "aiDescribe" => {
            sqlx::query("UPDATE packs SET description='' WHERE id=$1 AND description=$2").bind(pack).bind(value["description"].as_str().unwrap_or_default()).execute(&s.db).await?;
        }
        // The pack goes back to its own (English) description.
        "aiThai" => {}
        "aiArtist" => {
            let slug = value["slug"].as_str().unwrap_or_default();
            if let Some(row) = sqlx::query("SELECT pack_ids,published FROM artists WHERE slug=$1").bind(slug).fetch_optional(&s.db).await? {
                let ids: Vec<String> = serde_json::from_str::<Vec<String>>(&row.get::<String, _>("pack_ids")).unwrap_or_default().into_iter().filter(|id| id != pack).collect();
                if ids.is_empty() && row.get::<i64, _>("published") == 0 && value["created"] == true {
                    sqlx::query("DELETE FROM artists WHERE slug=$1 AND published=0").bind(slug).execute(&s.db).await?;
                } else {
                    sqlx::query("UPDATE artists SET pack_ids=$1,updated_at=$2 WHERE slug=$3").bind(json!(ids).to_string()).bind(now).bind(slug).execute(&s.db).await?;
                }
            }
        }
        "aiSound" => {
            sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 AND field IN ('instrument','tags') AND updated_by=$2").bind(logical).bind(AUTO_AI).execute(&s.db).await?;
            resync_logical(&s, logical).await?;
        }
        _ => {
            sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 AND field='coverAssetId' AND updated_by=$2").bind(logical).bind(AUTO_AI).execute(&s.db).await?;
            // A web pick also stood as the pack's verified fallback: send it back to review.
            sqlx::query("UPDATE pack_web_covers SET state='review',cover_asset_id='' WHERE pack_id=$1 AND cover_asset_id=$2")
                .bind(pack)
                .bind(value["coverAssetId"].as_str().unwrap_or_default())
                .execute(&s.db)
                .await?;
            crate::pack_genre::spawn_resync(&s, pack);
        }
    }
    if input.field != "genreLookup" {
        record(&s, logical, &input.field, json!({"state": "undone", "at": now})).await?;
    }
    crate::admin::audit_now(&s, &actor.sub, "ai.undo", logical, json!({"field": input.field, "was": value}), "Undid an AI result").await?;
    announce(&s, "undo");
    Ok(Json(json!({ "ok": true })))
}

/// `POST /v1/admin/ai/activity/redo`: ask the AI about this item again.
pub async fn redo(State(s): State<AppState>, Staff(actor, ..): Staff<perm::CatalogWrite>, Json(input): Json<RecordInput>) -> ApiResult<Json<Value>> {
    checked(&input)?;
    let removed = sqlx::query("DELETE FROM metadata_overrides WHERE logical_key=$1 AND field=$2 AND updated_by=$3").bind(&input.logical_key).bind(&input.field).bind(AUTO_AI).execute(&s.db).await?.rows_affected();
    if removed == 0 {
        return Err(ApiError::not_found());
    }
    crate::admin::audit_now(&s, &actor.sub, "ai.redo", &input.logical_key, json!({"field": input.field}), "Asked the AI again").await?;
    announce(&s, "redo");
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thai_translation_is_checked_and_kept_in_step_with_its_source() {
        assert_eq!(parse_thai(r#"{"th": "ลูปกลองแนว Afro House อบอุ่น เหมาะกับเพลงจังหวะ 122 BPM"}"#).as_deref(), Some("ลูปกลองแนว Afro House อบอุ่น เหมาะกับเพลงจังหวะ 122 BPM"));
        assert_eq!(parse_thai(r#"{"th": "Warm afro house drum loops"}"#), None, "not Thai");
        assert_eq!(parse_thai(r#"{"th": "ดูที่ http://x.example"}"#), None, "no links");
        assert_eq!(parse_thai("not json"), None);
        let now = 1_000_000_000_000;
        assert!(translation_due(&Value::Null, "A", now));
        assert!(!translation_due(&json!({"state": "found", "source": "A"}), "A", now));
        assert!(translation_due(&json!({"state": "found", "source": "A"}), "B", now), "the description changed");
        assert!(!translation_due(&json!({"state": "undone", "source": "A"}), "A", now));
        assert!(!translation_due(&json!({"state": "none", "source": "A", "at": now}), "A", now));
        assert!(is_thai("เสียง") && !is_thai("sound"));
    }

    #[test]
    fn descriptions_must_be_sure_short_and_plain() {
        let ok = parse_describe("```json\n{\"description\":\"Warm afro house grooves with live percussion and deep basslines.\",\"tags\":[\"Afro\",\"percussion\",\"<b>\",\"percussion\"],\"confidence\":0.8}\n```").unwrap();
        assert_eq!(ok.tags, ["afro", "percussion"]);
        assert!(parse_describe("{\"description\":\"Short\",\"tags\":[],\"confidence\":0.9}").is_none());
        assert!(parse_describe("{\"description\":\"Visit https://example.com for more grooves today\",\"confidence\":0.9}").is_none());
        assert!(parse_describe("{\"description\":\"Warm afro house grooves with live percussion.\",\"confidence\":0.3}").is_none());
        assert!(parse_describe("not json").is_none());
    }

    #[test]
    fn an_artist_must_be_named_in_the_title_and_not_be_a_store() {
        let lenno = parse_artist("{\"artist\":\"Lenno\",\"confidence\":0.9,\"tagline\":\"Funky house\",\"style\":\"Bouncy disco loops.\"}", "Splice Sounds Lenno Sample Pack Vol 1").unwrap();
        assert_eq!(lenno.name, "Lenno");
        assert!(parse_artist("{\"artist\":\"Splice\",\"confidence\":0.99}", "Splice Sounds Lenno Sample Pack").is_none());
        assert!(parse_artist("{\"artist\":\"Daft Punk\",\"confidence\":0.99}", "Splice Sounds Lenno Sample Pack").is_none(), "a guess not in the title");
        assert!(parse_artist("{\"artist\":\"Lenno\",\"confidence\":0.5}", "Splice Sounds Lenno Sample Pack").is_none());
        assert_eq!(slug("Lenno & Friends!"), "lenno-friends");
    }

    #[test]
    fn sound_types_come_only_from_the_vocabulary() {
        let picks = parse_sounds("{\"items\":[{\"i\":0,\"type\":\"kicks\",\"confidence\":0.9},{\"i\":1,\"type\":\"spaceship\",\"confidence\":0.9},{\"i\":2,\"type\":\"clap\",\"confidence\":0.2},{\"i\":9,\"type\":\"kick\",\"confidence\":1}]}", 3);
        assert_eq!(picks, [Some("kick"), None, None]);
    }

    #[test]
    fn search_filters_are_checked() {
        let f = parse_search("{\"genres\":[\"dnb\",\"Made Up\"],\"types\":[\"hats\"],\"instruments\":[\"drums\"],\"bpmMin\":180,\"bpmMax\":160,\"key\":\"F# minor\",\"text\":\"dark gritty\"}");
        assert_eq!(f["genres"], json!(["Drum & Bass"]));
        assert_eq!(f["types"], json!(["hi-hat"]));
        assert_eq!(f["instruments"], json!(["Drums"]));
        assert_eq!((f["bpmMin"].as_i64(), f["bpmMax"].as_i64()), (Some(160), Some(180)));
        assert_eq!(f["key"], "F# minor");
        assert_eq!(parse_search("{\"key\":\"H major\",\"bpmMin\":5}")["key"], Value::Null);
        assert_eq!(parse_pick("{\"index\":1,\"confidence\":0.9}", 2, 0.8), Some(1));
        assert_eq!(parse_pick("{\"index\":5,\"confidence\":0.9}", 2, 0.8), None);
    }
}
