use serde::{Deserialize, Serialize};

/// Supported streaming services and platforms.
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
    Tiktok,
    Instagram,
    Twitter,
    Facebook,
    Reddit,
    Twitch,
    Vimeo,
    Dailymotion,
    Bilibili,
    Other,
}

impl std::fmt::Display for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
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
            Self::Tiktok => "TikTok",
            Self::Instagram => "Instagram",
            Self::Twitter => "Twitter/X",
            Self::Facebook => "Facebook",
            Self::Reddit => "Reddit",
            Self::Twitch => "Twitch",
            Self::Vimeo => "Vimeo",
            Self::Dailymotion => "Dailymotion",
            Self::Bilibili => "Bilibili",
            Self::Other => "Other",
        }
    }

    pub fn is_video_platform(self) -> bool {
        matches!(
            self,
            Self::Tiktok
                | Self::Instagram
                | Self::Twitter
                | Self::Facebook
                | Self::Reddit
                | Self::Twitch
                | Self::Vimeo
                | Self::Dailymotion
                | Self::Bilibili
        )
    }

    pub fn is_music_platform(self) -> bool {
        !self.is_video_platform() && self != Self::Other
    }
}

/// Download mode — audio only or full video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadMode {
    Audio,
    Video,
}

impl Default for DownloadMode {
    fn default() -> Self {
        Self::Audio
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
    /// Best video quality (4K/1080p MP4).
    BestVideo,
    /// Standard video (720p MP4).
    StandardVideo,
}

impl Default for Quality {
    fn default() -> Self {
        Self::Lossless
    }
}

impl Quality {
    pub fn mode(self) -> DownloadMode {
        match self {
            Self::BestVideo | Self::StandardVideo => DownloadMode::Video,
            _ => DownloadMode::Audio,
        }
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
    /// A live stream has no end and cannot be downloaded.
    #[serde(default)]
    pub live: bool,
    /// The streaming app whose link led to this match.
    #[serde(default)]
    pub matched_from: Option<Service>,
}

/// Tracks the state of a download job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Converting,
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
    pub mode: DownloadMode,
    pub status: DownloadStatus,
    /// 0.0 – 1.0
    pub progress: f64,
    /// Bytes per second, while downloading.
    pub speed: Option<f64>,
    pub eta_secs: Option<f64>,
    /// Order in which jobs were added.
    pub order: u64,
    /// Destination path once finished.
    pub output_path: Option<String>,
    /// Human-readable error when status == Failed.
    pub error: Option<String>,
    /// Output format extension (e.g. "flac", "mp3", "mp4").
    pub format: Option<String>,
}

/// A completed download stored in local history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub service: Service,
    pub quality: Quality,
    pub format: String,
    pub file_path: String,
    pub file_size: u64,
    #[serde(default)]
    pub thumbnail: Option<String>,
    pub source_url: String,
    pub downloaded_at: String,
}

/// Storage information for the download directory.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageInfo {
    pub download_dir: String,
    pub total_files: u64,
    pub total_size: u64,
    pub total_size_human: String,
}
