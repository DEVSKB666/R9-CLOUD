//! Odesli (song.link) resolver: Spotify/Apple/Tidal link → Deezer track ID.

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::HashMap;

const ODESLI_API: &str = "https://api.song.link/v1-alpha.1/links";

#[derive(Debug, Deserialize)]
struct OdesliResponse {
    #[serde(default, rename = "linksByPlatform")]
    links_by_platform: HashMap<String, PlatformLink>,
    #[serde(default, rename = "entitiesByUniqueId")]
    entities_by_unique_id: HashMap<String, Entity>,
}

#[derive(Debug, Deserialize)]
struct PlatformLink {
    #[serde(default, rename = "entityUniqueId")]
    entity_unique_id: String,
}

#[derive(Debug, Deserialize)]
struct Entity {
    #[serde(default)]
    id: String,
    #[serde(default)]
    platforms: Vec<String>,
}

/// Resolve a streaming link to a Deezer track ID via Odesli.
/// Returns None if the link cannot be resolved.
pub async fn resolve_to_deezer(url: &str) -> Result<Option<String>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .context("build odesli client")?;

    let resp = client
        .get(ODESLI_API)
        .query(&[("url", url)])
        .send()
        .await
        .context("odesli request")?;

    if !resp.status().is_success() {
        bail!("Odesli returned HTTP {}", resp.status());
    }

    let data: OdesliResponse = resp.json().await.context("parse odesli response")?;

    if let Some(deezer) = data.links_by_platform.get("deezer") {
        let entity_id = &deezer.entity_unique_id;
        if let Some(entity) = data.entities_by_unique_id.get(entity_id) {
            if !entity.id.is_empty() {
                return Ok(Some(entity.id.clone()));
            }
        }
        let deezer_id = entity_id
            .strip_prefix("DEEZER_SONG::")
            .map(|s| s.to_string());
        if deezer_id.is_some() {
            return Ok(deezer_id);
        }
    }

    Ok(None)
}

/// Check if a URL is from a service that needs resolution (not YouTube/SoundCloud/Deezer).
pub fn needs_resolution(url: &str) -> bool {
    let url = url.to_lowercase();
    let needs = ["spotify.com", "spotify.link", "music.apple.com", "itunes.apple.com", "tidal.com", "qobuz.com"];
    needs.iter().any(|host| url.contains(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_resolution_detects_streaming_links() {
        assert!(needs_resolution("https://open.spotify.com/track/xyz"));
        assert!(needs_resolution("https://music.apple.com/us/album/foo/123?i=456"));
        assert!(needs_resolution("https://tidal.com/browse/track/789"));
        assert!(!needs_resolution("https://www.youtube.com/watch?v=abc"));
        assert!(!needs_resolution("https://www.deezer.com/track/123"));
        assert!(!needs_resolution("https://soundcloud.com/artist/song"));
    }
}
