use anyhow::{bail, Context, Result};
use md5::{Digest, Md5};
use reqwest::Client;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

const API_BASE: &str = "https://www.qobuz.com/api.json/0.2";

/// Qobuz format IDs — higher = better quality.
const FMT_HIRES_192: u32 = 27; // FLAC 24-bit ≤192kHz
const FMT_HIRES_96: u32 = 7;   // FLAC 24-bit ≤96kHz
const FMT_LOSSLESS: u32 = 6;   // FLAC 16-bit 44.1kHz
const FMT_MP3_320: u32 = 5;    // MP3 320kbps

/// Build Qobuz client with auth token.
pub fn build_client(token: &str, app_id: &str) -> Result<Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-user-auth-token", token.parse().context("token header")?);
    headers.insert("x-app-id", app_id.parse().context("app-id header")?);
    Client::builder()
        .default_headers(headers)
        .build()
        .context("build qobuz client")
}

/// Search tracks on Qobuz.
pub async fn search(client: &Client, query: &str, limit: u32) -> Result<Vec<super::types::SearchResult>> {
    #[derive(Deserialize)]
    struct SearchResp {
        tracks: Option<TracksObj>,
    }
    #[derive(Deserialize)]
    struct TracksObj {
        items: Option<Vec<QTrack>>,
    }
    #[derive(Deserialize)]
    struct QTrack {
        id: u64,
        title: Option<String>,
        duration: Option<f64>,
        performer: Option<ArtistObj>,
        album: Option<AlbumObj>,
    }
    #[derive(Deserialize)]
    struct ArtistObj {
        name: Option<String>,
    }
    #[derive(Deserialize)]
    struct AlbumObj {
        title: Option<String>,
        image: Option<ImageObj>,
    }
    #[derive(Deserialize)]
    struct ImageObj {
        large: Option<String>,
    }

    let resp: SearchResp = client
        .get(format!("{API_BASE}/track/search"))
        .query(&[("query", query), ("limit", &limit.to_string())])
        .send()
        .await?
        .json()
        .await
        .context("qobuz search")?;

    Ok(resp
        .tracks
        .and_then(|t| t.items)
        .unwrap_or_default()
        .into_iter()
        .map(|t| super::types::SearchResult {
            id: t.id.to_string(),
            title: t.title.unwrap_or_default(),
            artist: t.performer.and_then(|a| a.name).unwrap_or_default(),
            album: t.album.as_ref().and_then(|a| a.title.clone()),
            duration_secs: t.duration,
            thumbnail: t.album.and_then(|a| a.image).and_then(|i| i.large),
            url: format!("https://www.qobuz.com/track/{}", t.id),
            service: super::types::Service::Qobuz,
            live: false,
            matched_from: None,
        })
        .collect())
}

/// Extract track ID from a Qobuz URL.
pub fn extract_track_id(url: &str) -> Option<String> {
    // https://www.qobuz.com/xx-xx/track/12345
    // https://open.qobuz.com/track/12345
    if let Some(pos) = url.find("/track/") {
        let after = &url[pos + 7..];
        let id: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !id.is_empty() {
            return Some(id);
        }
    }
    None
}

/// Download a track natively from Qobuz.
/// Returns (audio_path, cover_path).
pub async fn download(
    client: &Client,
    app_id: &str,
    app_secret: &str,
    track_id: &str,
    quality: super::types::Quality,
    out_dir: &Path,
    on_progress: impl Fn(f64),
) -> Result<(PathBuf, Option<PathBuf>)> {
    // 1. Get track metadata
    let track = get_track_meta(client, track_id).await?;

    // 2. Get signed download URL
    let format_id = match quality {
        super::types::Quality::Lossless => FMT_HIRES_192,
        super::types::Quality::High => FMT_LOSSLESS,
        _ => FMT_MP3_320,
    };

    let (download_url, actual_format) =
        get_file_url(client, app_secret, track_id, format_id).await?;

    // 3. Download the file (Qobuz serves unencrypted streams)
    let ext = if actual_format >= FMT_LOSSLESS { "flac" } else { "mp3" };
    let safe_title = sanitize(&track.title);
    let safe_artist = sanitize(&track.artist);
    let filename = format!("{safe_artist} - {safe_title}.{ext}");
    let out_path = out_dir.join(&filename);

    download_file(client, &download_url, &out_path, &on_progress).await?;

    // 4. Download cover art
    let cover_path = if let Some(ref url) = track.cover_url {
        let cp = out_dir.join(format!("{safe_artist} - {safe_title}.jpg"));
        if let Ok(resp) = client.get(url).send().await {
            if let Ok(bytes) = resp.bytes().await {
                tokio::fs::write(&cp, &bytes).await.ok();
                Some(cp)
            } else { None }
        } else { None }
    } else { None };

    Ok((out_path, cover_path))
}

struct TrackMeta {
    title: String,
    artist: String,
    cover_url: Option<String>,
}

async fn get_track_meta(client: &Client, track_id: &str) -> Result<TrackMeta> {
    #[derive(Deserialize)]
    struct Resp {
        title: Option<String>,
        performer: Option<Perf>,
        album: Option<Alb>,
    }
    #[derive(Deserialize)]
    struct Perf { name: Option<String> }
    #[derive(Deserialize)]
    struct Alb { image: Option<Img> }
    #[derive(Deserialize)]
    struct Img { large: Option<String> }

    let resp: Resp = client
        .get(format!("{API_BASE}/track/get"))
        .query(&[("track_id", track_id)])
        .send()
        .await?
        .json()
        .await
        .context("qobuz track meta")?;

    Ok(TrackMeta {
        title: resp.title.unwrap_or_else(|| "Unknown".into()),
        artist: resp.performer.and_then(|p| p.name).unwrap_or_else(|| "Unknown".into()),
        cover_url: resp.album.and_then(|a| a.image).and_then(|i| i.large),
    })
}

/// Get a signed file URL from Qobuz.
/// Returns (url, actual_format_id).
async fn get_file_url(
    client: &Client,
    app_secret: &str,
    track_id: &str,
    format_id: u32,
) -> Result<(String, u32)> {
    // Try formats from best to worst
    let formats = match format_id {
        27 => vec![FMT_HIRES_192, FMT_HIRES_96, FMT_LOSSLESS, FMT_MP3_320],
        7 => vec![FMT_HIRES_96, FMT_LOSSLESS, FMT_MP3_320],
        6 => vec![FMT_LOSSLESS, FMT_MP3_320],
        _ => vec![FMT_MP3_320],
    };

    for fmt in &formats {
        if let Ok(url) = try_get_url(client, app_secret, track_id, *fmt).await {
            return Ok((url, *fmt));
        }
    }

    bail!("Could not get Qobuz download URL for track {track_id}")
}

async fn try_get_url(
    client: &Client,
    app_secret: &str,
    track_id: &str,
    format_id: u32,
) -> Result<String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();

    // Build request signature
    let sig_input = format!("trackgetFileUrlformat_id{format_id}intentstreamtrack_id{track_id}{ts}{app_secret}");
    let sig = format!("{:x}", Md5::digest(sig_input.as_bytes()));

    #[derive(Deserialize)]
    struct UrlResp {
        url: Option<String>,
    }

    let resp: UrlResp = client
        .get(format!("{API_BASE}/track/getFileUrl"))
        .query(&[
            ("track_id", track_id),
            ("format_id", &format_id.to_string()),
            ("intent", "stream"),
            ("request_ts", &ts.to_string()),
            ("request_sig", &sig),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
        .context("qobuz getFileUrl")?;

    resp.url
        .filter(|u| !u.is_empty())
        .ok_or_else(|| anyhow::anyhow!("No URL in Qobuz response"))
}

async fn download_file(
    client: &Client,
    url: &str,
    out_path: &Path,
    on_progress: &impl Fn(f64),
) -> Result<()> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(out_path).await?;
    let bytes = resp.bytes().await?;

    file.write_all(&bytes).await?;
    file.flush().await?;

    if total > 0 {
        on_progress(1.0);
    }

    Ok(())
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
