use serde::{Deserialize, Serialize};

/// Supported streaming services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Youtube,
    YoutubeMusic,
    Soundcloud,
    Bandcamp,
    Spotify,
    AppleMusic,
    Tidal,
    Qobuz,
    Deezer,
}

impl Service {
    pub fn label(self) -> &'static str {
        match self {
            Self::Youtube => "YouTube",
            Self::YoutubeMusic => "YouTube Music",
            Self::Soundcloud => "SoundCloud",
            Self::Bandcamp => "Bandcamp",
            Self::Spotify => "Spotify",
            Self::AppleMusic => "Apple Music",
            Self::Tidal => "Tidal",
            Self::Qobuz => "Qobuz",
            Self::Deezer => "Deezer",
        }
    }
}

/// Desired output quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    /// Best available lossless (FLAC / ALAC).
    Lossless,
    /// High-bitrate lossy — 320 kbps MP3 or OGG.
    High,
    /// Standard lossy — 256 kbps AAC or equivalent.
    Standard,
}

impl Default for Quality {
    fn default() -> Self {
        Self::Lossless
    }
}

/// A single search result from any service.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<f64>,
    pub thumbnail: Option<String>,
    pub url: String,
    pub service: Service,
}

/// Tracks the state of a download job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Converting,
    EmbeddingMetadata,
    Done,
    Failed,
}

/// Full state of a queued or in-progress download.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub thumbnail: Option<String>,
    pub url: String,
    pub service: Service,
    pub quality: Quality,
    pub status: DownloadStatus,
    /// 0.0 – 1.0
    pub progress: f64,
    /// Destination path once finished.
    pub output_path: Option<String>,
    /// Human-readable error when status == Failed.
    pub error: Option<String>,
    /// Output format extension (e.g. "flac", "mp3").
    pub format: Option<String>,
}

/// Progress event emitted to the frontend via Tauri events.
#[derive(Debug, Clone, Serialize)]
pub struct ProgressEvent {
    pub job_id: String,
    pub status: DownloadStatus,
    pub progress: f64,
    pub output_path: Option<String>,
    pub error: Option<String>,
}
