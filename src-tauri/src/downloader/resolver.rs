//! Cross-platform resolver: Spotify/Apple/Tidal link → Deezer track ID.
//!
//! Strategy: extract artist + title metadata from the source platform,
//! then search the Deezer public API (no auth needed) to find a match.
//! Odesli/song.link API was deprecated (PUBLIC_API_ACCESS_DEPRECATED).

use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;

const DEEZER_SEARCH: &str = "https://api.deezer.com/search";
const ITUNES_LOOKUP: &str = "https://itunes.apple.com/lookup";

fn http_client() -> Result<Client> {
    Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .context("build resolver client")
}

struct TrackMeta {
    title: String,
    artist: String,
}

// ── Spotify metadata via embed page ──

async fn spotify_metadata(client: &Client, url: &str) -> Result<TrackMeta> {
    // Extract track ID from URL
    let track_id = url
        .split("/track/")
        .nth(1)
        .and_then(|s| s.split('?').next())
        .context("no Spotify track ID in URL")?;

    let embed_url = format!("https://open.spotify.com/embed/track/{track_id}");
    let html = client
        .get(&embed_url)
        .send()
        .await
        .context("spotify embed fetch")?
        .text()
        .await
        .context("read spotify embed")?;

    // The embed page has JSON-LD with "name" fields: first = track, second = artist
    let names: Vec<String> = html
        .match_indices("\"name\":\"")
        .filter_map(|(i, _)| {
            let rest = &html[i + 8..];
            rest.find('"').map(|end| rest[..end].to_string())
        })
        .collect();

    let title = names.first().context("no track name in embed")?.clone();
    let artist = names.get(1).cloned().unwrap_or_default();

    Ok(TrackMeta { title, artist })
}

// ── Apple Music metadata via iTunes Lookup API ──

#[derive(Debug, Deserialize)]
struct ItunesResponse {
    results: Vec<ItunesResult>,
}

#[derive(Debug, Deserialize)]
struct ItunesResult {
    #[serde(default, rename = "trackName")]
    track_name: String,
    #[serde(default, rename = "artistName")]
    artist_name: String,
}

async fn apple_metadata(client: &Client, url: &str) -> Result<TrackMeta> {
    // Apple Music URLs: .../album/name/<album_id>?i=<track_id>
    // or .../song/name/<track_id>
    let track_id = if let Some(i_param) = url.split("?i=").nth(1) {
        i_param.split('&').next().unwrap_or("").to_string()
    } else {
        // /song/<name>/<id> format
        url.split('/')
            .last()
            .and_then(|s| s.split('?').next())
            .unwrap_or("")
            .to_string()
    };

    if track_id.is_empty() || !track_id.chars().all(|c| c.is_ascii_digit()) {
        anyhow::bail!("cannot extract Apple Music track ID from URL");
    }

    let resp: ItunesResponse = client
        .get(ITUNES_LOOKUP)
        .query(&[("id", track_id.as_str()), ("entity", "song")])
        .send()
        .await
        .context("itunes lookup")?
        .json()
        .await
        .context("parse itunes response")?;

    // First result with a trackName is the song
    let track = resp
        .results
        .iter()
        .find(|r| !r.track_name.is_empty())
        .context("no track in iTunes response")?;

    Ok(TrackMeta {
        title: track.track_name.clone(),
        artist: track.artist_name.clone(),
    })
}

// ── Tidal metadata via page scrape ──

async fn tidal_metadata(client: &Client, url: &str) -> Result<TrackMeta> {
    let html = client
        .get(url)
        .send()
        .await
        .context("tidal page fetch")?
        .text()
        .await?;

    // Tidal puts og:title as "Track - Artist"
    let title_tag = html
        .find("og:title")
        .and_then(|i| html[i..].find("content=\""))
        .map(|offset| {
            let start = html.find("og:title").unwrap() + offset + 9;
            let rest = &html[start..];
            rest.split('"').next().unwrap_or("")
        })
        .unwrap_or("");

    if title_tag.is_empty() {
        anyhow::bail!("cannot extract Tidal metadata");
    }

    let parts: Vec<&str> = title_tag.splitn(2, " - ").collect();
    let (title, artist) = if parts.len() == 2 {
        (parts[0].to_string(), parts[1].to_string())
    } else {
        (title_tag.to_string(), String::new())
    };

    Ok(TrackMeta { title, artist })
}

// ── Deezer search ──

#[derive(Debug, Deserialize)]
struct DeezerSearchResponse {
    data: Vec<DeezerTrack>,
}

#[derive(Debug, Deserialize)]
struct DeezerTrack {
    id: u64,
}

async fn search_deezer(client: &Client, meta: &TrackMeta) -> Result<Option<String>> {
    let query = if meta.artist.is_empty() {
        meta.title.clone()
    } else {
        format!("artist:\"{}\" track:\"{}\"", meta.artist, meta.title)
    };

    let resp: DeezerSearchResponse = client
        .get(DEEZER_SEARCH)
        .query(&[("q", query.as_str()), ("limit", "1")])
        .send()
        .await
        .context("deezer search")?
        .json()
        .await
        .context("parse deezer search")?;

    Ok(resp.data.first().map(|t| t.id.to_string()))
}

// ── Public API ──

/// Resolve a streaming link to a Deezer track ID.
/// Extracts metadata from the source platform, then searches Deezer.
pub async fn resolve_to_deezer(url: &str) -> Result<Option<String>> {
    let client = http_client()?;
    let lower = url.to_lowercase();

    let meta = if lower.contains("spotify.com") || lower.contains("spotify.link") {
        spotify_metadata(&client, url).await?
    } else if lower.contains("music.apple.com") || lower.contains("itunes.apple.com") {
        apple_metadata(&client, url).await?
    } else if lower.contains("tidal.com") {
        tidal_metadata(&client, url).await?
    } else if lower.contains("qobuz.com") {
        // Qobuz uses similar og:title pattern
        tidal_metadata(&client, url).await?
    } else {
        anyhow::bail!("unsupported platform for resolution");
    };

    tracing::info!(
        title = %meta.title,
        artist = %meta.artist,
        "Extracted metadata, searching Deezer"
    );

    search_deezer(&client, &meta).await
}

/// Check if a URL needs resolution (not YouTube/SoundCloud/Deezer — those have direct download).
pub fn needs_resolution(url: &str) -> bool {
    let url = url.to_lowercase();
    let needs = [
        "spotify.com",
        "spotify.link",
        "music.apple.com",
        "itunes.apple.com",
        "tidal.com",
        "qobuz.com",
    ];
    needs.iter().any(|host| url.contains(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_resolution_detects_streaming_links() {
        assert!(needs_resolution("https://open.spotify.com/track/xyz"));
        assert!(needs_resolution(
            "https://music.apple.com/us/album/foo/123?i=456"
        ));
        assert!(needs_resolution("https://tidal.com/browse/track/789"));
        assert!(!needs_resolution("https://www.youtube.com/watch?v=abc"));
        assert!(!needs_resolution("https://www.deezer.com/track/123"));
        assert!(!needs_resolution("https://soundcloud.com/artist/song"));
    }
}
