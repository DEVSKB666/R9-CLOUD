use anyhow::{bail, Context, Result};
use blowfish::cipher::{BlockDecryptMut, KeyIvInit};
use md5::{Digest, Md5};
use reqwest::Client;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

type BlowfishCbcDec = cbc::Decryptor<blowfish::Blowfish>;

const GW_API: &str = "https://www.deezer.com/ajax/gw-light.php";
const MEDIA_API: &str = "https://media.deezer.com/v1/get_url";
const BF_SECRET: &[u8] = b"g4el58wc0zvf9na1";
const CHUNK_SIZE: usize = 2048;
const STRIPE_SIZE: usize = 2048 * 3; // 6144

/// Deezer track metadata from GW API.
#[derive(Debug, Deserialize)]
struct GwTrack {
    #[serde(rename = "SNG_ID")]
    id: String,
    #[serde(rename = "SNG_TITLE")]
    title: String,
    #[serde(rename = "ART_NAME")]
    artist: String,
    #[serde(rename = "ALB_TITLE")]
    album: Option<String>,
    #[serde(rename = "ALB_PICTURE")]
    cover_hash: Option<String>,
    #[serde(rename = "DURATION")]
    duration: Option<String>,
    #[serde(rename = "TRACK_TOKEN")]
    track_token: Option<String>,
    #[serde(rename = "MD5_ORIGIN")]
    md5_origin: Option<String>,
    #[serde(rename = "MEDIA_VERSION")]
    media_version: Option<String>,
}

/// Build an authenticated Deezer HTTP client using the ARL cookie.
pub fn build_client(arl: &str) -> Result<Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::COOKIE,
        format!("arl={arl}").parse().context("cookie header")?,
    );
    Client::builder()
        .default_headers(headers)
        .build()
        .context("build deezer client")
}

/// Get a GW API token for authenticated requests.
async fn get_api_token(client: &Client) -> Result<String> {
    #[derive(Deserialize)]
    struct Resp {
        results: TokenResult,
    }
    #[derive(Deserialize)]
    struct TokenResult {
        #[serde(rename = "checkForm")]
        check_form: Option<String>,
    }

    let resp: Resp = client
        .post(GW_API)
        .query(&[("method", "deezer.getUserData"), ("api_version", "1.0"), ("api_token", "")])
        .send()
        .await?
        .json()
        .await
        .context("parse getUserData")?;

    resp.results
        .check_form
        .filter(|t| !t.is_empty())
        .ok_or_else(|| anyhow::anyhow!("Deezer ARL cookie is invalid or expired"))
}

/// Search tracks on Deezer.
pub async fn search(client: &Client, query: &str, limit: u32) -> Result<Vec<super::types::SearchResult>> {
    #[derive(Deserialize)]
    struct ApiResp {
        data: Option<Vec<ApiTrack>>,
    }
    #[derive(Deserialize)]
    struct ApiTrack {
        id: u64,
        title: String,
        duration: Option<f64>,
        artist: Option<ArtistObj>,
        album: Option<AlbumObj>,
        link: Option<String>,
    }
    #[derive(Deserialize)]
    struct ArtistObj {
        name: Option<String>,
    }
    #[derive(Deserialize)]
    struct AlbumObj {
        title: Option<String>,
        cover_big: Option<String>,
    }

    let resp: ApiResp = client
        .get("https://api.deezer.com/search")
        .query(&[("q", query), ("limit", &limit.to_string())])
        .send()
        .await?
        .json()
        .await
        .context("deezer search")?;

    Ok(resp
        .data
        .unwrap_or_default()
        .into_iter()
        .map(|t| super::types::SearchResult {
            id: t.id.to_string(),
            title: t.title,
            artist: t.artist.and_then(|a| a.name).unwrap_or_default(),
            album: t.album.as_ref().and_then(|a| a.title.clone()),
            duration_secs: t.duration,
            thumbnail: t.album.and_then(|a| a.cover_big),
            url: t.link.unwrap_or_else(|| format!("https://www.deezer.com/track/{}", t.id)),
            service: super::types::Service::Deezer,
            live: false,
            matched_from: None,
        })
        .collect())
}

/// Extract Deezer track ID from a URL.
pub fn extract_track_id(url: &str) -> Option<String> {
    // https://www.deezer.com/track/123456
    // https://deezer.page.link/xxx (needs redirect)
    if let Some(pos) = url.find("/track/") {
        let after = &url[pos + 7..];
        let id: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !id.is_empty() {
            return Some(id);
        }
    }
    None
}

/// Download a track natively from Deezer using ARL cookie.
/// Returns (audio_path, cover_path).
pub async fn download(
    client: &Client,
    track_id: &str,
    quality: super::types::Quality,
    out_dir: &Path,
    on_progress: impl Fn(f64),
) -> Result<(PathBuf, Option<PathBuf>)> {
    let api_token = get_api_token(client).await?;

    // 1. Get track metadata via GW API
    let track = get_track_info(client, &api_token, track_id).await?;

    // 2. Get stream URL
    let (stream_url, is_flac) = get_stream_url(client, &track, quality).await?;

    // 3. Derive Blowfish key for this track
    let bf_key = derive_bf_key(&track.id);

    // 4. Download and decrypt
    let ext = if is_flac { "flac" } else { "mp3" };
    let safe_title = sanitize_filename(&track.title);
    let safe_artist = sanitize_filename(&track.artist);
    let filename = format!("{safe_artist} - {safe_title}.{ext}");
    let out_path = out_dir.join(&filename);

    download_and_decrypt(client, &stream_url, &bf_key, &out_path, &on_progress).await?;

    // 5. Download cover art
    let cover_path = if let Some(ref hash) = track.cover_hash {
        let cover_url = format!("https://e-cdns-images.dzcdn.net/images/cover/{hash}/1200x1200-000000-80-0-0.jpg");
        let cp = out_dir.join(format!("{safe_artist} - {safe_title}.jpg"));
        if let Ok(bytes) = client.get(&cover_url).send().await?.bytes().await {
            tokio::fs::write(&cp, &bytes).await.ok();
            Some(cp)
        } else {
            None
        }
    } else {
        None
    };

    Ok((out_path, cover_path))
}

async fn get_track_info(client: &Client, api_token: &str, track_id: &str) -> Result<GwTrack> {
    #[derive(Deserialize)]
    struct Resp {
        results: GwTrack,
    }

    let body = serde_json::json!({ "sng_id": track_id });
    let resp: Resp = client
        .post(GW_API)
        .query(&[
            ("method", "song.getData"),
            ("api_version", "1.0"),
            ("api_token", api_token),
        ])
        .json(&body)
        .send()
        .await?
        .json()
        .await
        .context("get track info")?;

    Ok(resp.results)
}

async fn get_stream_url(
    client: &Client,
    track: &GwTrack,
    quality: super::types::Quality,
) -> Result<(String, bool)> {
    let token = track
        .track_token
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("No track token — track may be unavailable"))?;

    // Try FLAC first, fall back to MP3 320, then MP3 128
    let formats: Vec<(&str, bool)> = match quality {
        super::types::Quality::Lossless => vec![("FLAC", true), ("MP3_320", false), ("MP3_128", false)],
        super::types::Quality::High => vec![("MP3_320", false), ("MP3_128", false)],
        _ => vec![("MP3_128", false)],
    };

    for (fmt, is_flac) in &formats {
        let body = serde_json::json!({
            "license_token": token,
            "media": [{
                "type": "FULL",
                "formats": [{ "cipher": "BF_CBC_STRIPE", "format": fmt }]
            }],
            "track_tokens": [token]
        });

        #[derive(Deserialize)]
        struct MediaResp {
            data: Option<Vec<MediaData>>,
        }
        #[derive(Deserialize)]
        struct MediaData {
            media: Option<Vec<MediaItem>>,
        }
        #[derive(Deserialize)]
        struct MediaItem {
            sources: Option<Vec<Source>>,
        }
        #[derive(Deserialize)]
        struct Source {
            url: Option<String>,
        }

        if let Ok(resp) = client
            .post(MEDIA_API)
            .json(&body)
            .send()
            .await
        {
            if let Ok(mr) = resp.json::<MediaResp>().await {
                if let Some(url) = mr
                    .data
                    .and_then(|d| d.into_iter().next())
                    .and_then(|d| d.media)
                    .and_then(|m| m.into_iter().next())
                    .and_then(|m| m.sources)
                    .and_then(|s| s.into_iter().next())
                    .and_then(|s| s.url)
                {
                    return Ok((url, *is_flac));
                }
            }
        }
    }

    bail!("Could not get Deezer stream URL for track {}", track.id)
}

/// Derive Blowfish decryption key from track ID.
fn derive_bf_key(track_id: &str) -> Vec<u8> {
    let hash = format!("{:x}", Md5::digest(track_id.as_bytes()));
    let hash_bytes = hash.as_bytes();
    let mut key = vec![0u8; 16];
    for i in 0..16 {
        key[i] = hash_bytes[i] ^ hash_bytes[i + 16] ^ BF_SECRET[i];
    }
    key
}

/// Download encrypted stream and decrypt using Blowfish CBC stripe pattern.
async fn download_and_decrypt(
    client: &Client,
    url: &str,
    bf_key: &[u8],
    out_path: &Path,
    on_progress: &impl Fn(f64),
) -> Result<()> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(0);
    let bytes = resp.bytes().await?;

    let mut output = tokio::fs::File::create(out_path).await?;
    let mut written = 0u64;
    let len = bytes.len();
    let mut pos = 0;

    while pos < len {
        let remaining = len - pos;
        let stripe_end = pos + remaining.min(STRIPE_SIZE);

        if remaining >= CHUNK_SIZE {
            // First 2048 bytes of each stripe are Blowfish CBC encrypted
            let encrypted = &bytes[pos..pos + CHUNK_SIZE];
            let iv = [0u8; 8]; // zero IV
            let mut buf = encrypted.to_vec();
            // Pad to block size (8 bytes) if needed
            let pad = (8 - (buf.len() % 8)) % 8;
            buf.extend(std::iter::repeat(0u8).take(pad));

            if let Ok(decryptor) = BlowfishCbcDec::new_from_slices(bf_key, &iv) {
                for chunk in buf.chunks_mut(8) {
                    if chunk.len() == 8 {
                        let block = blowfish::cipher::generic_array::GenericArray::from_mut_slice(chunk);
                        decryptor.clone().decrypt_block_mut(block);
                    }
                }
            }
            output.write_all(&buf[..CHUNK_SIZE]).await?;
            written += CHUNK_SIZE as u64;

            // Rest of the stripe is plaintext
            if stripe_end > pos + CHUNK_SIZE {
                let plain = &bytes[pos + CHUNK_SIZE..stripe_end];
                output.write_all(plain).await?;
                written += plain.len() as u64;
            }
        } else {
            // Last partial stripe — plaintext
            output.write_all(&bytes[pos..stripe_end]).await?;
            written += (stripe_end - pos) as u64;
        }

        pos = stripe_end;
        if total > 0 {
            on_progress(written as f64 / total as f64);
        }
    }

    output.flush().await?;
    Ok(())
}

fn sanitize_filename(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}
