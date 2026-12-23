/** Supported streaming services and platforms. */
export type StreamingService =
  | "youtube"
  | "youtube_music"
  | "soundcloud"
  | "bandcamp"
  | "spotify"
  | "apple_music"
  | "tidal"
  | "qobuz"
  | "deezer"
  | "tiktok"
  | "instagram"
  | "twitter"
  | "facebook"
  | "reddit"
  | "twitch"
  | "vimeo"
  | "dailymotion"
  | "bilibili"
  | "other";

/** Download quality — audio and video. */
export type DownloadQuality =
  | "lossless"
  | "high"
  | "standard"
  | "best_video"
  | "standard_video";

/** Download mode. */
export type DownloadMode = "audio" | "video";

/** A search result from any service. */
export interface SearchResult {
  id: string;
  title: string;
  artist: string;
  album?: string;
  duration_secs?: number;
  thumbnail?: string;
  url: string;
  service: StreamingService;
}

/** Download status. */
export type DownloadStatus =
  | "queued"
  | "downloading"
  | "converting"
  | "embedding_metadata"
  | "done"
  | "failed";

/** A download job. */
export interface DownloadJob {
  id: string;
  title: string;
  artist: string;
  album?: string;
  thumbnail?: string;
  url: string;
  service: StreamingService;
  quality: DownloadQuality;
  mode: DownloadMode;
  status: DownloadStatus;
  progress: number;
  output_path?: string;
  cover_path?: string;
  error?: string;
  format?: string;
}

/** Progress event from the backend. */
export interface ProgressEvent {
  job_id: string;
  status: DownloadStatus;
  progress: number;
  output_path?: string;
  error?: string;
}

/** A completed download in history. */
export interface HistoryEntry {
  id: string;
  title: string;
  artist: string;
  album?: string;
  service: StreamingService;
  quality: DownloadQuality;
  format: string;
  file_path: string;
  file_size: number;
  cover_path?: string;
  source_url: string;
  downloaded_at: string;
}

/** Storage info for the download directory. */
export interface StorageInfo {
  download_dir: string;
  total_files: number;
  total_size: number;
  total_size_human: string;
}

/** Service display metadata. */
export interface ServiceMeta {
  id: StreamingService;
  label: string;
  color: string;
  gradient: string;
  maxQuality: string;
  category: "music" | "video";
}

/** All supported services with their display info. */
export const SERVICES: ServiceMeta[] = [
  // ── Music ──
  {
    id: "youtube",
    label: "YouTube",
    color: "#FF0000",
    gradient: "linear-gradient(135deg, #FF0000, #CC0000)",
    maxQuality: "Opus 251kbps",
    category: "music",
  },
  {
    id: "youtube_music",
    label: "YouTube Music",
    color: "#FF0000",
    gradient: "linear-gradient(135deg, #FF0000, #990000)",
    maxQuality: "Opus 251kbps",
    category: "music",
  },
  {
    id: "soundcloud",
    label: "SoundCloud",
    color: "#FF5500",
    gradient: "linear-gradient(135deg, #FF7700, #FF3300)",
    maxQuality: "AAC 256kbps",
    category: "music",
  },
  {
    id: "bandcamp",
    label: "Bandcamp",
    color: "#1DA0C3",
    gradient: "linear-gradient(135deg, #1DA0C3, #0F7B9B)",
    maxQuality: "FLAC Lossless",
    category: "music",
  },
  {
    id: "spotify",
    label: "Spotify",
    color: "#1DB954",
    gradient: "linear-gradient(135deg, #1DB954, #1AA34A)",
    maxQuality: "OGG 320kbps",
    category: "music",
  },
  {
    id: "apple_music",
    label: "Apple Music",
    color: "#FC3C44",
    gradient: "linear-gradient(135deg, #FC3C44, #AF2CC5)",
    maxQuality: "ALAC 24-bit/192kHz",
    category: "music",
  },
  {
    id: "tidal",
    label: "Tidal",
    color: "#00FFFF",
    gradient: "linear-gradient(135deg, #00FFFF, #0080FF)",
    maxQuality: "FLAC 24-bit/192kHz",
    category: "music",
  },
  {
    id: "qobuz",
    label: "Qobuz",
    color: "#2C8C99",
    gradient: "linear-gradient(135deg, #2C8C99, #0A6670)",
    maxQuality: "FLAC 24-bit/192kHz",
    category: "music",
  },
  {
    id: "deezer",
    label: "Deezer",
    color: "#A238FF",
    gradient: "linear-gradient(135deg, #A238FF, #7C1FCC)",
    maxQuality: "FLAC 16-bit/44.1kHz",
    category: "music",
  },
  // ── Video ──
  {
    id: "tiktok",
    label: "TikTok",
    color: "#00F2EA",
    gradient: "linear-gradient(135deg, #00F2EA, #FF0050)",
    maxQuality: "1080p MP4",
    category: "video",
  },
  {
    id: "instagram",
    label: "Instagram",
    color: "#E4405F",
    gradient: "linear-gradient(135deg, #F58529, #DD2A7B, #8134AF)",
    maxQuality: "1080p MP4",
    category: "video",
  },
  {
    id: "twitter",
    label: "Twitter/X",
    color: "#1DA1F2",
    gradient: "linear-gradient(135deg, #1DA1F2, #0D8BD9)",
    maxQuality: "1080p MP4",
    category: "video",
  },
  {
    id: "facebook",
    label: "Facebook",
    color: "#1877F2",
    gradient: "linear-gradient(135deg, #1877F2, #0D65D9)",
    maxQuality: "1080p MP4",
    category: "video",
  },
  {
    id: "reddit",
    label: "Reddit",
    color: "#FF4500",
    gradient: "linear-gradient(135deg, #FF4500, #CC3700)",
    maxQuality: "1080p MP4",
    category: "video",
  },
  {
    id: "twitch",
    label: "Twitch",
    color: "#9146FF",
    gradient: "linear-gradient(135deg, #9146FF, #6441A5)",
    maxQuality: "1080p MP4",
    category: "video",
  },
  {
    id: "vimeo",
    label: "Vimeo",
    color: "#1AB7EA",
    gradient: "linear-gradient(135deg, #1AB7EA, #162221)",
    maxQuality: "4K MP4",
    category: "video",
  },
  {
    id: "dailymotion",
    label: "Dailymotion",
    color: "#0066DC",
    gradient: "linear-gradient(135deg, #0066DC, #004A9F)",
    maxQuality: "1080p MP4",
    category: "video",
  },
  {
    id: "bilibili",
    label: "Bilibili",
    color: "#00A1D6",
    gradient: "linear-gradient(135deg, #00A1D6, #FB7299)",
    maxQuality: "4K MP4",
    category: "video",
  },
];

export const MUSIC_SERVICES = SERVICES.filter((s) => s.category === "music");
export const VIDEO_SERVICES = SERVICES.filter((s) => s.category === "video");

export function getServiceMeta(id: StreamingService): ServiceMeta {
  return SERVICES.find((s) => s.id === id) ?? SERVICES[0];
}

/** Format duration in seconds to mm:ss */
export function formatDuration(secs?: number): string {
  if (!secs) return "--:--";
  const m = Math.floor(secs / 60);
  const s = Math.floor(secs % 60);
  return `${m}:${s.toString().padStart(2, "0")}`;
}

/** Format file size to human readable. */
export function formatFileSize(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let size = bytes;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit++;
  }
  return `${size.toFixed(1)} ${units[unit]}`;
}

/** Format ISO date to relative time. */
export function formatRelativeTime(isoDate: string): string {
  const date = new Date(isoDate);
  const now = new Date();
  const diffMs = now.getTime() - date.getTime();
  const diffMins = Math.floor(diffMs / 60000);
  if (diffMins < 1) return "just now";
  if (diffMins < 60) return `${diffMins}m ago`;
  const diffHrs = Math.floor(diffMins / 60);
  if (diffHrs < 24) return `${diffHrs}h ago`;
  const diffDays = Math.floor(diffHrs / 24);
  if (diffDays < 7) return `${diffDays}d ago`;
  return date.toLocaleDateString();
}
