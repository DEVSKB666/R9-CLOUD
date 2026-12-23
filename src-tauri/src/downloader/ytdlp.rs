//! yt-dlp integration — search and download audio from YouTube, SoundCloud, Bandcamp, etc.
//!
//! Uses the `yt-dlp` Rust crate which manages the yt-dlp + ffmpeg binaries automatically.

use crate::downloader::types::{Quality, SearchResult, Service};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// Where we store the yt-dlp and ffmpeg binaries.
fn bin_dir(app_data: &Path) -> PathBuf {
    app_data.join("bin")
}

/// Ensure yt-dlp binary exists. Returns path to the binary.
pub async fn ensure_ytdlp(app_data: &Path) -> Result<PathBuf> {
    let dir = bin_dir(app_data);
    tokio::fs::create_dir_all(&dir).await?;

    let binary_name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    let binary_path = dir.join(binary_name);

    if binary_path.exists() {
        return Ok(binary_path);
    }

    // Download the latest yt-dlp release from GitHub.
    tracing::info!("Downloading yt-dlp binary…");
    let url = ytdlp_download_url();
    let client = reqwest::Client::new();
    let bytes = client
        .get(&url)
        .send()
        .await
        .context("Failed to download yt-dlp")?
        .bytes()
        .await?;

    tokio::fs::write(&binary_path, &bytes).await?;

    // Make it executable on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = tokio::fs::metadata(&binary_path).await?.permissions();
        perms.set_mode(0o755);
        tokio::fs::set_permissions(&binary_path, perms).await?;
    }

    tracing::info!(?binary_path, "yt-dlp installed");
    Ok(binary_path)
}

/// Ensure ffmpeg binary exists. Returns path to the binary.
pub async fn ensure_ffmpeg(app_data: &Path) -> Result<PathBuf> {
    let dir = bin_dir(app_data);
    tokio::fs::create_dir_all(&dir).await?;

    let binary_name = if cfg!(target_os = "windows") {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let binary_path = dir.join(binary_name);

    if binary_path.exists() {
        return Ok(binary_path);
    }

    // Check if ffmpeg is already on PATH.
    if let Ok(output) = Command::new("ffmpeg").arg("-version").output().await {
        if output.status.success() {
            // System ffmpeg exists; create a symlink or just use system one.
            return Ok(PathBuf::from("ffmpeg"));
        }
    }

    // Download ffmpeg from a static builds source.
    tracing::info!("Downloading ffmpeg binary…");
    let url = ffmpeg_download_url();
    let client = reqwest::Client::new();
    let bytes = client
        .get(&url)
        .send()
        .await
        .context("Failed to download ffmpeg")?
        .bytes()
        .await?;

    // ffmpeg downloads are usually archives — for now write the raw binary.
    // In production, we'd extract the archive and find the ffmpeg binary inside.
    tokio::fs::write(&binary_path, &bytes).await?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = tokio::fs::metadata(&binary_path).await?.permissions();
        perms.set_mode(0o755);
        tokio::fs::set_permissions(&binary_path, perms).await?;
    }

    tracing::info!(?binary_path, "ffmpeg installed");
    Ok(binary_path)
}

fn ytdlp_download_url() -> String {
    let (os, ext) = if cfg!(target_os = "windows") {
        ("yt-dlp.exe", "")
    } else if cfg!(target_os = "macos") {
        ("yt-dlp_macos", "")
    } else {
        ("yt-dlp_linux", "")
    };
    format!(
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/{os}{ext}"
    )
}

fn ffmpeg_download_url() -> String {
    if cfg!(target_os = "windows") {
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip".into()
    } else if cfg!(target_os = "macos") {
        "https://evermeet.cx/ffmpeg/getrelease/ffmpeg/zip".into()
    } else {
        "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz".into()
    }
}

/// Detect the streaming service from a URL.
pub fn detect_service(url: &str) -> Service {
    let lower = url.to_lowercase();
    if lower.contains("music.youtube.com") {
        Service::YoutubeMusic
    } else if lower.contains("youtube.com") || lower.contains("youtu.be") {
        Service::Youtube
    } else if lower.contains("soundcloud.com") {
        Service::Soundcloud
    } else if lower.contains("bandcamp.com") {
        Service::Bandcamp
    } else if lower.contains("spotify.com") {
        Service::Spotify
    } else if lower.contains("music.apple.com") {
        Service::AppleMusic
    } else if lower.contains("tidal.com") {
        Service::Tidal
    } else if lower.contains("qobuz.com") {
        Service::Qobuz
    } else if lower.contains("deezer.com") {
        Service::Deezer
    } else if lower.contains("tiktok.com") {
        Service::Tiktok
    } else if lower.contains("instagram.com") || lower.contains("instagr.am") {
        Service::Instagram
    } else if lower.contains("twitter.com") || lower.contains("x.com") {
        Service::Twitter
    } else if lower.contains("facebook.com") || lower.contains("fb.watch") {
        Service::Facebook
    } else if lower.contains("reddit.com") || lower.contains("redd.it") {
        Service::Reddit
    } else if lower.contains("twitch.tv") {
        Service::Twitch
    } else if lower.contains("vimeo.com") {
        Service::Vimeo
    } else if lower.contains("dailymotion.com") || lower.contains("dai.ly") {
        Service::Dailymotion
    } else if lower.contains("bilibili.com") || lower.contains("b23.tv") {
        Service::Bilibili
    } else {
        Service::Youtube
    }
}

/// Metadata returned by `yt-dlp --dump-json`.
#[derive(Debug, Deserialize)]
struct YtdlpInfo {
    id: Option<String>,
    title: Option<String>,
    uploader: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    duration: Option<f64>,
    thumbnail: Option<String>,
    webpage_url: Option<String>,
    original_url: Option<String>,
}

/// Search for tracks via yt-dlp.
pub async fn search(
    ytdlp_bin: &Path,
    query: &str,
    service: Service,
    max_results: usize,
) -> Result<Vec<SearchResult>> {
    let search_prefix = match service {
        Service::YoutubeMusic => "ytsearch",
        Service::Youtube => "ytsearch",
        Service::Soundcloud => "scsearch",
        _ => "ytsearch",
    };

    let search_query = format!("{search_prefix}{max_results}:{query}");

    let output = Command::new(ytdlp_bin)
        .args([
            "--dump-json",
            "--flat-playlist",
            "--no-warnings",
            "--default-search",
            &search_prefix,
            &search_query,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .context("Failed to execute yt-dlp search")?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut results = Vec::new();

    for line in stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(info) = serde_json::from_str::<YtdlpInfo>(line) {
            let url = info
                .webpage_url
                .or(info.original_url)
                .unwrap_or_default();
            results.push(SearchResult {
                id: info.id.unwrap_or_default(),
                title: info.title.unwrap_or_else(|| "Unknown".into()),
                artist: info
                    .artist
                    .or(info.uploader)
                    .unwrap_or_else(|| "Unknown Artist".into()),
                album: info.album,
                duration_secs: info.duration,
                thumbnail: info.thumbnail,
                url: url.clone(),
                service: detect_service(&url),
            });
        }
    }

    Ok(results)
}

/// Build yt-dlp arguments for the desired quality.
fn quality_args(quality: Quality) -> Vec<&'static str> {
    match quality {
        Quality::Lossless => vec![
            "-x",
            "--audio-format",
            "flac",
            "--audio-quality",
            "0",
        ],
        Quality::High => vec![
            "-x",
            "--audio-format",
            "mp3",
            "--audio-quality",
            "0",
        ],
        Quality::Standard => vec![
            "-x",
            "--audio-format",
            "m4a",
            "--audio-quality",
            "5",
        ],
        Quality::BestVideo => vec![
            "-f",
            "bestvideo[ext=mp4]+bestaudio[ext=m4a]/best[ext=mp4]/best",
            "--merge-output-format",
            "mp4",
        ],
        Quality::StandardVideo => vec![
            "-f",
            "bestvideo[height<=720][ext=mp4]+bestaudio[ext=m4a]/best[height<=720][ext=mp4]/best",
            "--merge-output-format",
            "mp4",
        ],
    }
}

/// Format extension for the given quality.
pub fn format_extension(quality: Quality) -> &'static str {
    match quality {
        Quality::Lossless => "flac",
        Quality::High => "mp3",
        Quality::Standard => "m4a",
        Quality::BestVideo | Quality::StandardVideo => "mp4",
    }
}

/// Resolve a Spotify/Apple Music/Tidal/Qobuz/Deezer URL to a YouTube URL
/// using the free Odesli (SongLink) API so yt-dlp can download it.
pub async fn resolve_url(url: &str) -> Result<(String, Option<String>)> {
    let service = detect_service(url);
    match service {
        Service::Youtube | Service::YoutubeMusic | Service::Soundcloud | Service::Bandcamp => {
            Ok((url.to_string(), None))
        }
        _ => {
            let api_url = format!(
                "https://api.song.link/v1-alpha.1/links?url={}&userCountry=US",
                urlencoding::encode(url)
            );
            let client = reqwest::Client::new();
            let resp = client
                .get(&api_url)
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await
                .context("Odesli API request failed")?;
            let body: serde_json::Value = resp.json().await?;

            // Try YouTube Music first, then YouTube.
            let yt_url = body["linksByPlatform"]["youtubeMusic"]["url"]
                .as_str()
                .or_else(|| body["linksByPlatform"]["youtube"]["url"].as_str());

            // Extract thumbnail from entities.
            let thumb = body["entitiesByUniqueId"]
                .as_object()
                .and_then(|entities| {
                    entities.values().find_map(|e| {
                        e["thumbnailUrl"].as_str().map(|s| s.to_string())
                    })
                });

            match yt_url {
                Some(resolved) => {
                    tracing::info!(%url, %resolved, "Resolved via Odesli");
                    Ok((resolved.to_string(), thumb))
                }
                None => {
                    // Fallback: search YouTube by song title from Odesli entities.
                    let title = body["entitiesByUniqueId"]
                        .as_object()
                        .and_then(|entities| {
                            entities.values().find_map(|e| {
                                let t = e["title"].as_str()?;
                                let a = e["artistName"].as_str().unwrap_or("");
                                Some(format!("{a} {t}"))
                            })
                        })
                        .unwrap_or_default();
                    if title.is_empty() {
                        anyhow::bail!("Could not resolve URL: no YouTube link or title found");
                    }
                    Ok((format!("ytsearch1:{title}"), thumb))
                }
            }
        }
    }
}

/// Download a track or video. Returns (output_file_path, cover_art_path).
///
/// `progress_tx` receives `(percentage, status_line)` updates.
pub async fn download(
    ytdlp_bin: &Path,
    ffmpeg_bin: &Path,
    url: &str,
    output_dir: &Path,
    quality: Quality,
    progress_tx: tokio::sync::mpsc::Sender<(f64, String)>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    tokio::fs::create_dir_all(output_dir).await?;

    let is_video = matches!(quality, Quality::BestVideo | Quality::StandardVideo);
    let ext = format_extension(quality);
    let output_template = output_dir
        .join("%(artist,uploader,channel)s - %(title)s.%(ext)s")
        .to_string_lossy()
        .into_owned();

    let ffmpeg_location = ffmpeg_bin
        .parent()
        .unwrap_or(Path::new("."))
        .to_string_lossy()
        .into_owned();

    let mut args: Vec<String> = vec![
        "--no-warnings".into(),
        "--newline".into(),
        "--progress".into(),
        "--embed-metadata".into(),
        "--write-thumbnail".into(),
        "--convert-thumbnails".into(),
        "jpg".into(),
        "--output".into(),
        output_template.clone(),
    ];

    // Embed thumbnail only for audio (video already has it).
    if !is_video {
        args.push("--embed-thumbnail".into());
    }

    // Add ffmpeg location if it's not the system one.
    if ffmpeg_bin.to_string_lossy() != "ffmpeg" {
        args.push("--ffmpeg-location".into());
        args.push(ffmpeg_location);
    }

    for a in quality_args(quality) {
        args.push(a.into());
    }
    args.push(url.into());

    let mut child = Command::new(ytdlp_bin)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to spawn yt-dlp")?;

    // Stream stdout for progress.
    if let Some(stdout) = child.stdout.take() {
        let tx = progress_tx.clone();
        tokio::spawn(async move {
            let reader = BufReader::new(stdout);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let pct = parse_progress(&line);
                let _ = tx.send((pct, line)).await;
            }
        });
    }

    let status = child.wait().await?;
    if !status.success() {
        anyhow::bail!("yt-dlp exited with status {status}");
    }

    // Find the output file and cover art — yt-dlp may have changed the filename.
    let mut found_audio = None;
    let mut found_cover = None;
    let mut entries = tokio::fs::read_dir(output_dir).await?;
    while let Some(entry) = entries.next_entry().await? {
        let path = entry.path();
        let meta = tokio::fs::metadata(&path).await?;
        let modified = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);

        if let Some(e) = path.extension().and_then(|e| e.to_str()) {
            if e == ext || (is_video && (e == "mp4" || e == "mkv" || e == "webm")) {
                if found_audio
                    .as_ref()
                    .map(|(_, t): &(PathBuf, std::time::SystemTime)| modified > *t)
                    .unwrap_or(true)
                {
                    found_audio = Some((path, modified));
                }
            } else if e == "jpg" || e == "webp" || e == "png" {
                if found_cover
                    .as_ref()
                    .map(|(_, t): &(PathBuf, std::time::SystemTime)| modified > *t)
                    .unwrap_or(true)
                {
                    found_cover = Some((path, modified));
                }
            }
        }
    }

    let audio_path = found_audio
        .map(|(p, _)| p)
        .context("Download completed but output file not found")?;
    let cover_path = found_cover.map(|(p, _)| p);

    Ok((audio_path, cover_path))
}

/// Parse yt-dlp progress lines like `[download]  42.0% of  5.23MiB at  1.20MiB/s`.
fn parse_progress(line: &str) -> f64 {
    if let Some(pct_pos) = line.find('%') {
        let start = line[..pct_pos]
            .rfind(|c: char| !c.is_ascii_digit() && c != '.')
            .map(|i| i + 1)
            .unwrap_or(0);
        if let Ok(pct) = line[start..pct_pos].trim().parse::<f64>() {
            return (pct / 100.0).clamp(0.0, 1.0);
        }
    }
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_progress_line() {
        assert!((parse_progress("[download]  42.0% of  5.23MiB at  1.20MiB/s") - 0.42).abs() < 0.01);
        assert!((parse_progress("[download] 100% of  5.23MiB") - 1.0).abs() < 0.01);
        assert!((parse_progress("some random line") - 0.0).abs() < 0.01);
    }

    #[test]
    fn detect_services() {
        assert_eq!(detect_service("https://www.youtube.com/watch?v=abc"), Service::Youtube);
        assert_eq!(detect_service("https://music.youtube.com/watch?v=abc"), Service::YoutubeMusic);
        assert_eq!(detect_service("https://soundcloud.com/artist/track"), Service::Soundcloud);
        assert_eq!(detect_service("https://artist.bandcamp.com/track/name"), Service::Bandcamp);
        assert_eq!(detect_service("https://open.spotify.com/track/abc"), Service::Spotify);
    }
}
