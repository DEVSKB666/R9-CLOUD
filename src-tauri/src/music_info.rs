//! Song facts for the assistant, from Deezer's public catalogue.
//!
//! Only the open API (`api.deezer.com`) is used: no account, no credentials,
//! nothing of the user's is sent. Every number the assistant gives about a
//! song comes from here or from the 30-second preview measured on this
//! computer (`music_analyze_preview`), never from the model.
use crate::{blocking, err, Response};
use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::OnceLock, time::Duration};

const API: &str = "https://api.deezer.com";
/// A preview is about 30 s of MP3; anything far larger is not one.
const MAX_PREVIEW: usize = 4 * 1024 * 1024;
const MAX_JSON: usize = 2 * 1024 * 1024;

/// Hosts a preview may come from (Deezer redirects to its CDN).
fn deezer_host(host: &str) -> bool {
    host == "deezer.com" || host.ends_with(".deezer.com") || host.ends_with(".dzcdn.net")
}

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("R9-CLOUD/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            // Previews redirect to the CDN: follow, but only to Deezer over https.
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let url = attempt.url();
                if attempt.previous().len() < 4 && url.scheme() == "https" && url.host_str().is_some_and(deezer_host) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .expect("HTTP client")
    })
}

async fn bounded(response: reqwest::Response, max: usize) -> Result<Vec<u8>> {
    use futures_util::StreamExt;
    ensure!(response.content_length().is_none_or(|n| n as usize <= max), "The answer is too large");
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        ensure!(body.len() + chunk.len() <= max, "The answer is too large");
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn get(path: &str, query: &[(&str, String)]) -> Result<Value> {
    let response = client().get(format!("{API}{path}")).query(query).send().await.context("Deezer is out of reach")?.error_for_status()?;
    let value: Value = serde_json::from_slice(&bounded(response, MAX_JSON).await?).context("Deezer answered in an unknown format")?;
    if let Some(e) = value.get("error") {
        // Deezer's "no data" for a missing id is an answer, not a failure.
        if e["code"].as_i64() == Some(800) {
            return Ok(json!({ "missing": true }));
        }
        return Err(anyhow!("Deezer: {}", e["message"].as_str().unwrap_or("error")));
    }
    Ok(value)
}

fn text(v: &Value, max: usize) -> Value {
    v.as_str().map(|s| s.chars().filter(|c| !c.is_control()).take(max).collect::<String>()).map(Value::from).unwrap_or(Value::Null)
}

/// An https image from Deezer's CDN, else nothing.
fn image(v: &Value) -> Value {
    v.as_str().filter(|u| u.starts_with("https://") && url_host(u).is_some_and(deezer_host)).map(Value::from).unwrap_or(Value::Null)
}

fn url_host(url: &str) -> Option<&str> {
    url.strip_prefix("https://")?.split(['/', '?', '#']).next().filter(|h| !h.is_empty())
}

/// A positive number, or null (Deezer gives 0 for "unknown").
fn known(v: &Value) -> Value {
    v.as_f64().filter(|n| *n > 0.0 && n.is_finite()).map(Value::from).unwrap_or(Value::Null)
}

/// A song as the assistant sees it: what Deezer says, and nothing it does not.
pub(crate) fn track(t: &Value) -> Value {
    json!({
        "ref": format!("song:{}", t["id"].as_u64().unwrap_or_default()),
        "id": t["id"],
        "title": text(&t["title"], 200),
        "artist": text(&t["artist"]["name"], 120),
        "artistId": t["artist"]["id"],
        "album": text(&t["album"]["title"], 200),
        "albumId": t["album"]["id"],
        "cover": image(&t["album"]["cover_xl"]).as_str().map(Value::from).unwrap_or_else(|| image(&t["album"]["cover_big"])),
        "seconds": known(&t["duration"]),
        "bpm": known(&t["bpm"]),
        "gain": t["gain"].as_f64().map(Value::from).unwrap_or(Value::Null),
        "released": text(&t["release_date"], 10),
        "rank": known(&t["rank"]),
        "explicit": t["explicit_lyrics"].as_bool(),
        "preview": t["preview"].as_str().filter(|u| u.starts_with("https://")).map(Value::from).unwrap_or(Value::Null),
        "link": t["link"].as_str().filter(|u| u.starts_with("https://www.deezer.com/")).map(Value::from).unwrap_or(Value::Null),
    })
}

fn artist(a: &Value) -> Value {
    json!({
        "ref": format!("artist:{}", a["id"].as_u64().unwrap_or_default()),
        "id": a["id"],
        "name": text(&a["name"], 120),
        "picture": image(&a["picture_xl"]).as_str().map(Value::from).unwrap_or_else(|| image(&a["picture_big"])),
        "fans": known(&a["nb_fan"]),
        "albums": known(&a["nb_album"]),
        "link": a["link"].as_str().filter(|u| u.starts_with("https://www.deezer.com/")).map(Value::from).unwrap_or(Value::Null),
    })
}

fn list(v: &Value, f: fn(&Value) -> Value, max: usize) -> Vec<Value> {
    v["data"].as_array().map(Vec::as_slice).unwrap_or_default().iter().take(max).map(f).collect()
}

fn id_of(reference: &str, kind: &str) -> Result<u64> {
    reference.strip_prefix(kind).and_then(|r| r.strip_prefix(':')).unwrap_or(reference).parse().map_err(|_| anyhow!("Unknown {kind}"))
}

/// Songs matching a title and/or artist, best first.
#[tauri::command]
pub async fn music_find_song(query: String) -> Response<Value> {
    let q = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(1..=120).contains(&q.chars().count()) {
        return Err("Describe the song in 1-120 characters".into());
    }
    let found = get("/search", &[("q", q), ("limit", "8".into())]).await.map_err(err)?;
    Ok(json!({ "songs": list(&found, track, 8) }))
}

/// One song in full: album, release date, length and BPM when Deezer has them.
#[tauri::command]
pub async fn music_song(song: String) -> Response<Value> {
    let id = id_of(&song, "song").map_err(err)?;
    let t = get(&format!("/track/{id}"), &[]).await.map_err(err)?;
    if t["missing"] == true {
        return Ok(json!({ "missing": true }));
    }
    let mut out = track(&t);
    if let Some(album) = t["album"]["id"].as_u64() {
        // The album has the genres and label; the track alone does not.
        if let Ok(a) = get(&format!("/album/{album}"), &[]).await {
            out["label"] = text(&a["label"], 120);
            out["genres"] = json!(a["genres"]["data"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(|g| g["name"].as_str()).take(4).collect::<Vec<_>>());
            out["albumReleased"] = text(&a["release_date"], 10);
            out["tracks"] = known(&a["nb_tracks"]);
        }
    }
    Ok(out)
}

/// An artist by name: the best match, with top songs.
#[tauri::command]
pub async fn music_artist(query: String) -> Response<Value> {
    let q = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if !(1..=80).contains(&q.chars().count()) {
        return Err("Name the artist in 1-80 characters".into());
    }
    let found = get("/search/artist", &[("q", q), ("limit", "1".into())]).await.map_err(err)?;
    let Some(first) = found["data"].as_array().and_then(|a| a.first()) else {
        return Ok(json!({ "missing": true }));
    };
    let id = first["id"].as_u64().unwrap_or_default();
    let full = get(&format!("/artist/{id}"), &[]).await.map_err(err)?;
    let top = get(&format!("/artist/{id}/top"), &[("limit", "5".into())]).await.unwrap_or(Value::Null);
    let mut out = artist(&full);
    out["top"] = json!(list(&top, track, 5));
    Ok(out)
}

/// Artists Deezer relates to one found earlier.
#[tauri::command]
pub async fn music_similar_artists(artist_ref: String) -> Response<Value> {
    let id = id_of(&artist_ref, "artist").map_err(err)?;
    let related = get(&format!("/artist/{id}/related"), &[("limit", "8".into())]).await.map_err(err)?;
    Ok(json!({ "artists": list(&related, artist, 8) }))
}

/// Deezer's current top songs.
#[tauri::command]
pub async fn music_charts() -> Response<Value> {
    let chart = get("/chart/0/tracks", &[("limit", "10".into())]).await.map_err(err)?;
    Ok(json!({ "songs": list(&chart, track, 10) }))
}

/// The song's preview, saved once on this computer (it expires on Deezer's side).
async fn preview_file(app: &tauri::AppHandle, id: u64) -> Result<PathBuf> {
    use tauri::Manager;
    let dir = app.path().app_cache_dir()?.join("song-previews");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{id}.mp3"));
    if path.is_file() {
        return Ok(path);
    }
    let t = get(&format!("/track/{id}"), &[]).await?;
    let url = t["preview"].as_str().filter(|u| u.starts_with("https://") && url_host(u).is_some_and(deezer_host)).ok_or_else(|| anyhow!("Deezer has no preview of this song"))?;
    let response = client().get(url).send().await.context("The preview is out of reach")?.error_for_status()?;
    let bytes = bounded(response, MAX_PREVIEW).await?;
    ensure!(bytes.len() > 10_000, "The preview is empty");
    let temp = dir.join(format!("{id}.part"));
    std::fs::write(&temp, &bytes)?;
    std::fs::rename(&temp, &path)?;
    // Keep the cache small: the 40 newest previews.
    let mut files: Vec<_> = std::fs::read_dir(&dir)?.filter_map(|e| e.ok()).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    files.sort();
    for (_, old) in files.iter().rev().skip(40) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// Tempo and key measured from the song's 30-second preview, on this computer.
#[tauri::command]
pub async fn music_analyze_preview(app: tauri::AppHandle, song: String) -> Response<Value> {
    let id = id_of(&song, "song").map_err(err)?;
    let path = preview_file(&app, id).await.map_err(err)?;
    blocking(move || {
        let audio = r9_cloud_library::audio::decode_long(&path)?;
        let found = r9_cloud_library::audio::analyze(&audio);
        // The key from several stretches of the preview, with how sure it is.
        let key = r9_cloud_library::audio::song_key(&audio, 6, 8.0);
        Ok(json!({
            "ref": format!("song:{id}"),
            "bpm": found.bpm.map(|b| (b * 10.0).round() / 10.0),
            "key": key.key.or(found.key),
            "keySecond": key.second,
            "keyConfidence": key.confidence,
            "keyWindows": key.windows,
            "keyAgreeing": key.agreeing,
            "seconds": (audio.duration() * 10.0).round() / 10.0,
            "source": "preview",
        }))
    })
    .await
}

/// Play the song's preview in the app's song player.
#[tauri::command]
pub async fn music_play_preview(app: tauri::AppHandle, state: tauri::State<'_, crate::State>, song: String) -> Response<crate::stems::player::Status> {
    let id = id_of(&song, "song").map_err(err)?;
    let path = preview_file(&app, id).await.map_err(err)?;
    crate::stems::load_song(&state, path).await
}

/// Tempo, key, loudness and peak of a file on this computer. It is not uploaded.
#[tauri::command]
pub async fn music_analyze_file(path: String) -> Response<Value> {
    blocking(move || {
        let path = PathBuf::from(path);
        ensure!(path.is_file(), "Choose an audio file");
        let audio = r9_cloud_library::audio::decode_long(&path)?;
        let found = r9_cloud_library::audio::analyze(&audio.middle(30.0));
        // The whole song's key from stretches across it, with how sure it is.
        let key = r9_cloud_library::audio::song_key(&audio, 10, 10.0);
        let (lufs, peak) = r9_cloud_library::derive::loudness(&audio.samples, audio.channels as usize, audio.sample_rate);
        let peak_db = if peak > 0.0 { (20.0 * f64::from(peak).log10() * 10.0).round() / 10.0 } else { -144.0 };
        Ok(json!({
            "bpm": found.bpm.map(|b| (b * 10.0).round() / 10.0),
            "key": key.key.or(found.key),
            "keySecond": key.second,
            "keyConfidence": key.confidence,
            "keyWindows": key.windows,
            "keyAgreeing": key.agreeing,
            "seconds": (audio.duration() * 10.0).round() / 10.0,
            "lufs": lufs.map(|l| (l * 10.0).round() / 10.0),
            "peakDb": peak_db,
            "rate": audio.sample_rate,
            "channels": audio.channels,
            "source": "file",
        }))
    })
    .await
}

/// The address when it is a public web page: https on its own port, a real
/// domain (no IP address), no credentials, nothing on this computer or network.
fn public_page(raw: &str) -> Option<url::Url> {
    let url = url::Url::parse(raw.trim()).ok()?;
    let domain = url.domain()?.trim_end_matches('.');
    let own_network = !domain.contains('.') || [".local", ".localhost", ".internal", ".lan", ".home.arpa"].iter().any(|end| domain.ends_with(end));
    let plain = url.scheme() == "https" && url.port().is_none() && url.username().is_empty() && url.password().is_none();
    (plain && !own_network && raw.len() <= 2000).then_some(url)
}

/// Open a page the assistant cited in the system browser.
#[tauri::command]
pub fn music_open_link(url: String) -> Response<()> {
    let page = public_page(&url).ok_or("Only https web pages open from the assistant")?;
    open::that(page.as_str()).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_pages_open() {
        for bad in [
            "http://example.com", "file:///etc/passwd", "https://localhost:1420", "https://localhost./", "https://127.0.0.1/x", "https://2130706433/", "https://[::1]/", "https://user@example.com/x",
            "https://example.com:8443/", "https://nas.local/", "https://router.lan/", "https://", "javascript:alert(1)", "https://a b",
        ] {
            assert!(public_page(bad).is_none(), "{bad}");
        }
        assert_eq!(public_page(" https://songbpm.com/@the-weeknd/blinding-lights?q=1 ").unwrap().as_str(), "https://songbpm.com/@the-weeknd/blinding-lights?q=1");
    }

    #[test]
    fn a_track_keeps_only_what_deezer_said() {
        let raw = json!({
            "id": 908604612, "title": "Blinding Lights", "duration": 200, "bpm": 0, "rank": 950000, "release_date": "2019-11-29",
            "preview": "https://cdnt-preview.dzcdn.net/api/1/1/a.mp3", "link": "https://www.deezer.com/track/908604612",
            "artist": {"id": 4050205, "name": "The Weeknd"},
            "album": {"id": 1, "title": "After Hours", "cover_xl": "https://e-cdns-images.dzcdn.net/images/cover/x/1000x1000.jpg"}
        });
        let t = track(&raw);
        assert_eq!(t["ref"], "song:908604612");
        assert_eq!(t["bpm"], Value::Null, "0 means Deezer does not know");
        assert_eq!(t["seconds"], 200.0);
        assert_eq!(t["cover"], "https://e-cdns-images.dzcdn.net/images/cover/x/1000x1000.jpg");
        let spoofed = track(&json!({"id": 1, "album": {"cover_xl": "https://evil.example/x.jpg"}, "preview": "http://cdnt-preview.dzcdn.net/a.mp3", "link": "https://evil.example"}));
        assert_eq!((&spoofed["cover"], &spoofed["preview"], &spoofed["link"]), (&Value::Null, &Value::Null, &Value::Null));
    }

    #[test]
    fn refs_and_hosts_are_checked() {
        assert_eq!(id_of("song:42", "song").unwrap(), 42);
        assert_eq!(id_of("42", "song").unwrap(), 42);
        assert!(id_of("song:../x", "song").is_err());
        assert!(deezer_host("cdnt-preview.dzcdn.net") && deezer_host("api.deezer.com") && !deezer_host("deezer.com.evil.example"));
        assert_eq!(url_host("https://e-cdns-images.dzcdn.net/images/a.jpg"), Some("e-cdns-images.dzcdn.net"));
    }
}
