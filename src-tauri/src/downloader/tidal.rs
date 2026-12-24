use anyhow::{bail, Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

const API_BASE: &str = "https://api.tidal.com/v1";
const AUTH_URL: &str = "https://auth.tidal.com/v1/oauth2";
const CLIENT_ID: &str = "zU4XHVVkc2tDPo4t";
const CLIENT_SECRET: &str = "VJKhDFqJPqvsPVNBV6ukXTJmwlvbttP7wlMlrc72se4=";

/// Build Tidal client with access token.
pub fn build_client(access_token: &str) -> Result<Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        format!("Bearer {access_token}").parse().context("auth header")?,
    );
    Client::builder()
        .default_headers(headers)
        .build()
        .context("build tidal client")
}

/// Start OAuth2 device login flow — returns (device_code, user_code, verification_uri).
pub async fn start_device_login() -> Result<(String, String, String)> {
    let client = Client::new();

    #[derive(Deserialize)]
    struct DeviceResp {
        #[serde(rename = "deviceCode")]
        device_code: String,
        #[serde(rename = "userCode")]
        user_code: String,
        #[serde(rename = "verificationUri")]
        verification_uri: Option<String>,
        #[serde(rename = "verificationUriComplete")]
        verification_uri_complete: Option<String>,
    }

    let resp: DeviceResp = client
        .post(format!("{AUTH_URL}/device_authorization"))
        .form(&[
            ("client_id", CLIENT_ID),
            ("scope", "r_usr w_usr w_sub"),
        ])
        .send()
        .await?
        .json()
        .await
        .context("tidal device auth")?;

    let uri = resp
        .verification_uri_complete
        .or(resp.verification_uri)
        .unwrap_or_else(|| "https://link.tidal.com/AAAAA".into());

    Ok((resp.device_code, resp.user_code, uri))
}

/// Poll for token after user authorizes. Returns (access_token, refresh_token, user_id, country_code, expiry).
pub async fn poll_for_token(device_code: &str) -> Result<(String, String, String, String, i64)> {
    let client = Client::new();

    #[derive(Deserialize)]
    struct TokenResp {
        access_token: Option<String>,
        refresh_token: Option<String>,
        user: Option<UserObj>,
        expires_in: Option<i64>,
    }
    #[derive(Deserialize)]
    struct UserObj {
        #[serde(rename = "userId")]
        user_id: Option<u64>,
        #[serde(rename = "countryCode")]
        country_code: Option<String>,
    }

    let resp: TokenResp = client
        .post(format!("{AUTH_URL}/token"))
        .form(&[
            ("client_id", CLIENT_ID),
            ("client_secret", CLIENT_SECRET),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("scope", "r_usr w_usr w_sub"),
        ])
        .send()
        .await?
        .json()
        .await
        .context("tidal poll token")?;

    let access = resp.access_token.ok_or_else(|| anyhow::anyhow!("Waiting for user authorization"))?;
    let refresh = resp.refresh_token.unwrap_or_default();
    let user = resp.user.unwrap_or(UserObj { user_id: None, country_code: None });
    let uid = user.user_id.map(|u| u.to_string()).unwrap_or_default();
    let cc = user.country_code.unwrap_or_else(|| "US".into());
    let expiry = chrono::Utc::now().timestamp() + resp.expires_in.unwrap_or(86400);

    Ok((access, refresh, uid, cc, expiry))
}

/// Refresh an expired access token.
pub async fn refresh_token(refresh: &str) -> Result<(String, i64)> {
    let client = Client::new();

    #[derive(Deserialize)]
    struct Resp {
        access_token: Option<String>,
        expires_in: Option<i64>,
    }

    let resp: Resp = client
        .post(format!("{AUTH_URL}/token"))
        .form(&[
            ("client_id", CLIENT_ID),
            ("client_secret", CLIENT_SECRET),
            ("refresh_token", refresh),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await?
        .json()
        .await
        .context("tidal refresh")?;

    let token = resp.access_token.ok_or_else(|| anyhow::anyhow!("Refresh failed"))?;
    let expiry = chrono::Utc::now().timestamp() + resp.expires_in.unwrap_or(86400);
    Ok((token, expiry))
}

/// Search tracks on Tidal.
pub async fn search(client: &Client, country: &str, query: &str, limit: u32) -> Result<Vec<super::types::SearchResult>> {
    #[derive(Deserialize)]
    struct SearchResp {
        tracks: Option<TracksObj>,
    }
    #[derive(Deserialize)]
    struct TracksObj {
        items: Option<Vec<TTrack>>,
    }
    #[derive(Deserialize)]
    struct TTrack {
        id: u64,
        title: Option<String>,
        duration: Option<f64>,
        artists: Option<Vec<ArtObj>>,
        album: Option<AlbObj>,
        url: Option<String>,
    }
    #[derive(Deserialize)]
    struct ArtObj {
        name: Option<String>,
    }
    #[derive(Deserialize)]
    struct AlbObj {
        title: Option<String>,
        cover: Option<String>,
    }

    let resp: SearchResp = client
        .get(format!("{API_BASE}/search/tracks"))
        .query(&[
            ("query", query),
            ("limit", &limit.to_string()),
            ("countryCode", country),
        ])
        .send()
        .await?
        .json()
        .await
        .context("tidal search")?;

    Ok(resp
        .tracks
        .and_then(|t| t.items)
        .unwrap_or_default()
        .into_iter()
        .map(|t| {
            let artist = t
                .artists
                .as_ref()
                .and_then(|a| a.first())
                .and_then(|a| a.name.clone())
                .unwrap_or_default();
            let thumb = t
                .album
                .as_ref()
                .and_then(|a| a.cover.as_ref())
                .map(|c| {
                    format!(
                        "https://resources.tidal.com/images/{}/640x640.jpg",
                        c.replace('-', "/")
                    )
                });
            super::types::SearchResult {
                id: t.id.to_string(),
                title: t.title.unwrap_or_default(),
                artist,
                album: t.album.and_then(|a| a.title),
                duration_secs: t.duration,
                thumbnail: thumb,
                url: t.url.unwrap_or_else(|| format!("https://tidal.com/track/{}", t.id)),
                service: super::types::Service::Tidal,
                live: false,
                matched_from: None,
            }
        })
        .collect())
}

/// Download a track natively from Tidal.
pub async fn download(
    client: &Client,
    country: &str,
    track_id: &str,
    quality: super::types::Quality,
    out_dir: &Path,
    on_progress: impl Fn(f64),
) -> Result<(PathBuf, Option<PathBuf>)> {
    // 1. Get track metadata
    let meta = get_track_meta(client, country, track_id).await?;

    // 2. Get playback info
    let quality_str = match quality {
        super::types::Quality::Lossless => "HI_RES_LOSSLESS",
        super::types::Quality::High => "LOSSLESS",
        _ => "HIGH",
    };
    let stream = get_stream_url(client, track_id, quality_str).await?;

    // 3. Download
    let ext = if stream.is_flac { "flac" } else { "m4a" };
    let safe_title = sanitize(&meta.title);
    let safe_artist = sanitize(&meta.artist);
    let filename = format!("{safe_artist} - {safe_title}.{ext}");
    let out_path = out_dir.join(&filename);

    download_stream(client, &stream.url, &out_path, &on_progress).await?;

    // 4. Cover art
    let cover_path = if let Some(ref url) = meta.cover_url {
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

async fn get_track_meta(client: &Client, country: &str, track_id: &str) -> Result<TrackMeta> {
    #[derive(Deserialize)]
    struct Resp {
        title: Option<String>,
        artists: Option<Vec<AObj>>,
        album: Option<AlObj>,
    }
    #[derive(Deserialize)]
    struct AObj { name: Option<String> }
    #[derive(Deserialize)]
    struct AlObj { cover: Option<String> }

    let resp: Resp = client
        .get(format!("{API_BASE}/tracks/{track_id}"))
        .query(&[("countryCode", country)])
        .send()
        .await?
        .json()
        .await
        .context("tidal track meta")?;

    let cover = resp
        .album
        .and_then(|a| a.cover)
        .map(|c| format!("https://resources.tidal.com/images/{}/1280x1280.jpg", c.replace('-', "/")));

    Ok(TrackMeta {
        title: resp.title.unwrap_or_else(|| "Unknown".into()),
        artist: resp.artists.and_then(|a| a.into_iter().next()).and_then(|a| a.name).unwrap_or_else(|| "Unknown".into()),
        cover_url: cover,
    })
}

struct StreamInfo {
    url: String,
    is_flac: bool,
}

async fn get_stream_url(client: &Client, track_id: &str, quality: &str) -> Result<StreamInfo> {
    #[derive(Deserialize)]
    struct Resp {
        url: Option<String>,
        urls: Option<Vec<String>>,
        codec: Option<String>,
        #[serde(rename = "encryptionKey")]
        encryption_key: Option<String>,
        #[serde(rename = "manifestMimeType")]
        manifest_mime: Option<String>,
        manifest: Option<String>,
    }

    // Try qualities from best to worst
    let qualities = match quality {
        "HI_RES_LOSSLESS" => vec!["HI_RES_LOSSLESS", "HI_RES", "LOSSLESS", "HIGH"],
        "LOSSLESS" => vec!["LOSSLESS", "HIGH"],
        _ => vec!["HIGH"],
    };

    for q in qualities {
        let resp = client
            .get(format!("{API_BASE}/tracks/{track_id}/playbackinfopostpaywall"))
            .query(&[
                ("audioquality", q),
                ("playbackmode", "STREAM"),
                ("assetpresentation", "FULL"),
            ])
            .send()
            .await;

        if let Ok(r) = resp {
            if let Ok(info) = r.json::<Resp>().await {
                // Direct URL
                if let Some(url) = info.url.or_else(|| info.urls.and_then(|u| u.into_iter().next())) {
                    if info.encryption_key.is_none() {
                        let is_flac = info.codec.as_deref() == Some("flac")
                            || info.codec.as_deref() == Some("FLAC")
                            || q.contains("LOSSLESS");
                        return Ok(StreamInfo { url, is_flac });
                    }
                }

                // Base64 manifest (BTS format)
                if let Some(manifest_b64) = info.manifest {
                    if let Ok(decoded) = base64_decode(&manifest_b64) {
                        if let Ok(text) = String::from_utf8(decoded) {
                            // Try JSON manifest first
                            if let Ok(mj) = serde_json::from_str::<serde_json::Value>(&text) {
                                if let Some(url) = mj["urls"].as_array().and_then(|a| a.first()).and_then(|u| u.as_str()) {
                                    let is_flac = mj["codecs"].as_str().map(|c| c.contains("flac")).unwrap_or(false)
                                        || q.contains("LOSSLESS");
                                    return Ok(StreamInfo { url: url.to_string(), is_flac });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    bail!("Could not get Tidal stream URL for track {track_id}")
}

fn base64_decode(input: &str) -> Result<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(input)
        .context("base64 decode")
}

async fn download_stream(
    client: &Client,
    url: &str,
    out_path: &Path,
    on_progress: &impl Fn(f64),
) -> Result<()> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length().unwrap_or(0);
    let bytes = resp.bytes().await?;

    let mut file = tokio::fs::File::create(out_path).await?;
    file.write_all(&bytes).await?;
    file.flush().await?;

    if total > 0 {
        on_progress(1.0);
    }
    Ok(())
}

pub fn extract_track_id(url: &str) -> Option<String> {
    // https://tidal.com/track/12345
    // https://listen.tidal.com/track/12345
    if let Some(pos) = url.find("/track/") {
        let after = &url[pos + 7..];
        let id: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !id.is_empty() {
            return Some(id);
        }
    }
    None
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
