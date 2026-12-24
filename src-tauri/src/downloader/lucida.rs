//! Lucida streaming download provider — FLAC lossless from Qobuz/Tidal/Amazon
//! via lucida.to's public API.  No user credentials needed.
//!
//! Flow: GET page → parse SvelteKit blob → POST /api/load → poll handoff → download.
//! The main domain may require a Cloudflare `cf_clearance` cookie.
//! Handoff/download servers (`{server}.lucida.to`) are Cloudflare-free.

use anyhow::{bail, Context, Result};
use base64::Engine;
use reqwest::Client;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

const LUCIDA_BASE: &str = "https://lucida.to";
const LUCIDA_FALLBACK: &str = "https://lucida.su";

/// Build a Lucida HTTP client, optionally with a Cloudflare clearance cookie.
pub fn build_client(cf_clearance: Option<&str>, user_agent: Option<&str>) -> Result<Client> {
    let ua = user_agent.unwrap_or("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36");
    let mut builder = Client::builder()
        .user_agent(ua)
        .cookie_store(true)
        .timeout(std::time::Duration::from_secs(30));

    if let Some(cf) = cf_clearance {
        let jar = reqwest::cookie::Jar::default();
        jar.add_cookie_str(
            &format!("cf_clearance={cf}; Domain=.lucida.to; Path=/"),
            &LUCIDA_BASE.parse().unwrap(),
        );
        builder = builder.cookie_provider(std::sync::Arc::new(jar));
    }

    builder.build().context("build lucida client")
}

#[derive(Debug)]
struct PageData {
    csrf: String,
    csrf_fallback: String,
    expiry: i64,
    title: String,
    artist: String,
    cover_url: Option<String>,
    track_url: String,
}

/// Fetch the Lucida page for a track URL and extract SvelteKit data blob.
async fn fetch_page_data(client: &Client, base: &str, track_url: &str) -> Result<PageData> {
    let url = format!("{base}/?url={}&country=NL", urlencoding::encode(track_url));
    let resp = client.get(&url).send().await.context("lucida page fetch")?;

    if resp.status().as_u16() == 403 {
        bail!("Cloudflare challenge — need cf_clearance cookie");
    }
    let html = resp.text().await.context("read lucida page")?;

    let data_blob = extract_sveltekit_data(&html)
        .ok_or_else(|| anyhow::anyhow!("Cannot parse SvelteKit data from Lucida page"))?;

    parse_track_data(&data_blob, track_url)
}

fn extract_sveltekit_data(html: &str) -> Option<String> {
    // SvelteKit embeds data between specific delimiters
    let start_marker = r#","type":"data","data":"#;
    let end_marker = r#","uses":{"url":1}}];"#;

    let start = html.find(start_marker)? + start_marker.len();
    let rest = &html[start..];
    let end = rest.find(end_marker)?;
    Some(rest[..end].to_string())
}

fn parse_track_data(blob: &str, track_url: &str) -> Result<PageData> {
    let val: serde_json::Value = serde_json::from_str(blob)
        .or_else(|_| json5_parse(blob))
        .context("parse SvelteKit blob")?;

    // The blob structure matches lucidadl: pd["info"] has track/album data,
    // pd["token"] has the page-level token (for single tracks, double-base64 encoded).
    let info = &val["info"];
    let token_field = &val["token"];

    // For a single track: csrf comes from double-base64 decoding the token string.
    // For an album: each track has its own csrf in the tracks array.
    let (csrf, csrf_fallback, expiry) = if let Some(token_str) = token_field.as_str() {
        // Single track — token is double-base64 encoded
        let decoded = decode_double_base64(token_str).unwrap_or_default();
        let token_val: serde_json::Value = serde_json::from_str(&decoded).unwrap_or_default();
        (
            token_val["csrf"].as_str().unwrap_or("").to_string(),
            token_val["csrfFallback"].as_str().unwrap_or("").to_string(),
            token_val["expiry"].as_i64().unwrap_or(0),
        )
    } else if token_field.is_object() {
        (
            token_field["csrf"].as_str().unwrap_or("").to_string(),
            token_field["csrfFallback"].as_str().unwrap_or("").to_string(),
            token_field["expiry"].as_i64().unwrap_or(0),
        )
    } else {
        // Fallback: check info directly (single track page format)
        let csrf_val = info.get("csrf")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let fallback = info.get("csrfFallback")
            .and_then(|v| v.as_str())
            .unwrap_or(csrf_val);
        (csrf_val.to_string(), fallback.to_string(), 0)
    };

    let title = info["title"].as_str()
        .or_else(|| val["title"].as_str())
        .unwrap_or("Unknown")
        .to_string();
    let artist = {
        // Artists can be an array of objects or a plain string
        let artists = info.get("artists").and_then(|v| v.as_array());
        if let Some(arr) = artists {
            arr.iter()
                .filter_map(|a| a["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            info["artist"].as_str()
                .or_else(|| val["artist"].as_str())
                .unwrap_or("Unknown")
                .to_string()
        }
    };
    let cover_url = info["cover"].as_str()
        .or_else(|| val["cover"].as_str())
        .map(|s| s.to_string());

    if csrf.is_empty() {
        bail!("No CSRF token in Lucida response");
    }

    Ok(PageData {
        csrf,
        csrf_fallback,
        expiry,
        title,
        artist,
        cover_url,
        track_url: track_url.to_string(),
    })
}

/// Double base64 decode — mirrors lucidadl's _decode_single_track_token.
fn decode_double_base64(s: &str) -> Option<String> {
    let engine = base64::engine::general_purpose::STANDARD;
    let first = engine.decode(s.as_bytes()).ok()?;
    let first_str = String::from_utf8(first).ok()?;
    let second = engine.decode(first_str.as_bytes()).ok()?;
    String::from_utf8(second).ok()
}

fn json5_parse(s: &str) -> Result<serde_json::Value> {
    // Minimal JSON5 cleanup: remove trailing commas, single-quote strings
    let cleaned = s.replace(",}", "}").replace(",]", "]");
    serde_json::from_str(&cleaned).context("json5 fallback parse")
}

#[derive(Debug, Deserialize)]
struct HandoffResponse {
    handoff: Option<String>,
    server: Option<String>,
}

/// Start a download via Lucida's API. Returns (handoff_id, server_name).
async fn start_download(client: &Client, base: &str, page: &PageData, quality: &str) -> Result<(String, String)> {
    let body = serde_json::json!({
        "account": {"id": "NL", "type": "country"},
        "compat": false,
        "downscale": quality,
        "handoff": true,
        "metadata": true,
        "private": false,
        "token": {
            "expiry": page.expiry,
            "primary": page.csrf,
            "secondary": page.csrf_fallback,
        },
        "upload": {"enabled": false},
        "url": page.track_url,
    });

    let resp = client
        .post(format!("{base}/api/load?url=/api/fetch/stream/v2"))
        .json(&body)
        .send()
        .await
        .context("lucida start download")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        bail!("Lucida API error {status}: {text}");
    }

    let hr: HandoffResponse = resp.json().await.context("parse handoff response")?;
    let handoff = hr.handoff.ok_or_else(|| anyhow::anyhow!("No handoff ID"))?;
    let server = hr.server.ok_or_else(|| anyhow::anyhow!("No server name"))?;

    Ok((handoff, server))
}

#[derive(Debug, Deserialize)]
struct PollResponse {
    status: Option<String>,
    progress: Option<f64>,
}

/// Poll the handoff server until download is ready.
async fn poll_handoff(client: &Client, server: &str, handoff: &str, on_progress: &impl Fn(f64)) -> Result<()> {
    let poll_url = format!("https://{server}.lucida.to/api/fetch/request/{handoff}");
    let mut attempts = 0;
    loop {
        attempts += 1;
        if attempts > 120 {
            bail!("Lucida download timed out after 120 polls");
        }

        let resp = client.get(&poll_url).send().await.context("poll handoff")?;
        let pr: PollResponse = resp.json().await.context("parse poll response")?;

        if let Some(progress) = pr.progress {
            on_progress(progress.min(0.95));
        }

        match pr.status.as_deref() {
            Some("completed") => return Ok(()),
            Some("failed") | Some("error") => bail!("Lucida download failed on server"),
            _ => {}
        }

        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    }
}

/// Download the completed file from the handoff server.
async fn download_file(
    client: &Client,
    server: &str,
    handoff: &str,
    out_path: &Path,
    on_progress: &impl Fn(f64),
) -> Result<()> {
    let url = format!("https://{server}.lucida.to/api/fetch/request/{handoff}/download");
    let resp = client.get(&url).send().await.context("download from lucida")?;
    if !resp.status().is_success() {
        bail!("Download failed: HTTP {}", resp.status());
    }
    let total = resp.content_length().unwrap_or(0);
    let bytes = resp.bytes().await.context("read download bytes")?;

    let mut file = tokio::fs::File::create(out_path).await.context("create output file")?;
    file.write_all(&bytes).await?;
    file.flush().await?;

    if total > 0 {
        on_progress(1.0);
    }
    Ok(())
}

/// Determine file extension from content or default to flac.
fn extension_for_quality(quality: &str) -> &str {
    match quality {
        "flac" | "original" => "flac",
        "mp3" => "mp3",
        "ogg-vorbis" => "ogg",
        "opus" => "opus",
        "m4a-aac" => "m4a",
        "wav" => "wav",
        _ => "flac",
    }
}

/// Map our Quality enum to Lucida's downscale parameter.
pub fn quality_to_lucida(quality: super::types::Quality) -> &'static str {
    match quality {
        super::types::Quality::Lossless => "original",
        super::types::Quality::High => "flac",
        super::types::Quality::Standard => "mp3",
        _ => "original",
    }
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Full Lucida download — resolves any streaming link to lossless FLAC.
/// Returns (audio_path, cover_path).
pub async fn download_via_lucida(
    track_url: &str,
    quality: super::types::Quality,
    out_dir: &Path,
    cf_clearance: Option<&str>,
    on_progress: impl Fn(f64),
) -> Result<(PathBuf, Option<PathBuf>)> {
    let client = build_client(cf_clearance, None)?;
    let lucida_quality = quality_to_lucida(quality);

    // Try primary, fallback to secondary
    let page = match fetch_page_data(&client, LUCIDA_BASE, track_url).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(%e, "Primary Lucida failed, trying fallback");
            fetch_page_data(&client, LUCIDA_FALLBACK, track_url)
                .await
                .context("Both Lucida servers failed")?
        }
    };

    let (handoff, server) = match start_download(&client, LUCIDA_BASE, &page, lucida_quality).await {
        Ok(r) => r,
        Err(_) => start_download(&client, LUCIDA_FALLBACK, &page, lucida_quality)
            .await
            .context("start Lucida download")?,
    };

    on_progress(0.1);
    poll_handoff(&client, &server, &handoff, &on_progress).await?;

    let ext = extension_for_quality(lucida_quality);
    let safe_title = sanitize(&page.title);
    let safe_artist = sanitize(&page.artist);
    let filename = format!("{safe_artist} - {safe_title}.{ext}");
    let out_path = out_dir.join(&filename);

    download_file(&client, &server, &handoff, &out_path, &on_progress).await?;

    // Download cover art
    let cover_path = if let Some(ref cover_url) = page.cover_url {
        let cp = out_dir.join(format!("{safe_artist} - {safe_title}.jpg"));
        if let Ok(resp) = client.get(cover_url).send().await {
            if let Ok(bytes) = resp.bytes().await {
                tokio::fs::write(&cp, &bytes).await.ok();
                Some(cp)
            } else { None }
        } else { None }
    } else {
        None
    };

    Ok((out_path, cover_path))
}

/// Check if a URL is from a streaming service that Lucida can handle.
pub fn lucida_supports(url: &str) -> bool {
    let url = url.to_lowercase();
    ["spotify.com", "spotify.link", "music.apple.com", "tidal.com",
     "qobuz.com", "deezer.com", "music.amazon", "music.youtube.com"]
        .iter()
        .any(|host| url.contains(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lucida_supports_various_services() {
        assert!(lucida_supports("https://open.spotify.com/track/xyz"));
        assert!(lucida_supports("https://music.apple.com/us/album/foo/123?i=456"));
        assert!(lucida_supports("https://tidal.com/browse/track/789"));
        assert!(lucida_supports("https://www.deezer.com/track/123"));
        assert!(lucida_supports("https://music.amazon.com/albums/something"));
        assert!(!lucida_supports("https://www.youtube.com/watch?v=abc"));
        assert!(!lucida_supports("https://soundcloud.com/artist/song"));
    }

    #[test]
    fn quality_mapping() {
        assert_eq!(quality_to_lucida(super::super::types::Quality::Lossless), "original");
        assert_eq!(quality_to_lucida(super::super::types::Quality::High), "flac");
        assert_eq!(quality_to_lucida(super::super::types::Quality::Standard), "mp3");
    }

    #[test]
    fn extension_for_quality_works() {
        assert_eq!(extension_for_quality("original"), "flac");
        assert_eq!(extension_for_quality("flac"), "flac");
        assert_eq!(extension_for_quality("mp3"), "mp3");
        assert_eq!(extension_for_quality("wav"), "wav");
    }
}
