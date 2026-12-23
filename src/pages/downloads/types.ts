/** Supported streaming services. */
export type StreamingService =
  | "youtube"
  | "youtube_music"
  | "soundcloud"
  | "bandcamp"
  | "spotify"
  | "apple_music"
  | "tidal"
  | "qobuz"
  | "deezer";

/** Download quality. */
export type DownloadQuality = "lossless" | "high" | "standard";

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
  status: DownloadStatus;
  progress: number;
  output_path?: string;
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

/** Service display metadata. */
export interface ServiceMeta {
  id: StreamingService;
  label: string;
  color: string;
  gradient: string;
  maxQuality: string;
}

/** All supported services with their display info. */
export const SERVICES: ServiceMeta[] = [
  {
    id: "youtube",
    label: "YouTube",
    color: "#FF0000",
    gradient: "linear-gradient(135deg, #FF0000, #CC0000)",
    maxQuality: "Opus 251kbps",
  },
  {
    id: "youtube_music",
    label: "YouTube Music",
    color: "#FF0000",
    gradient: "linear-gradient(135deg, #FF0000, #990000)",
    maxQuality: "Opus 251kbps",
  },
  {
    id: "soundcloud",
    label: "SoundCloud",
    color: "#FF5500",
    gradient: "linear-gradient(135deg, #FF7700, #FF3300)",
    maxQuality: "AAC 256kbps",
  },
  {
    id: "bandcamp",
    label: "Bandcamp",
    color: "#1DA0C3",
    gradient: "linear-gradient(135deg, #1DA0C3, #0F7B9B)",
    maxQuality: "FLAC Lossless",
  },
  {
    id: "spotify",
    label: "Spotify",
    color: "#1DB954",
    gradient: "linear-gradient(135deg, #1DB954, #1AA34A)",
    maxQuality: "OGG 320kbps",
  },
  {
    id: "apple_music",
    label: "Apple Music",
    color: "#FC3C44",
    gradient: "linear-gradient(135deg, #FC3C44, #AF2CC5)",
    maxQuality: "ALAC 24-bit/192kHz",
  },
  {
    id: "tidal",
    label: "Tidal",
    color: "#00FFFF",
    gradient: "linear-gradient(135deg, #00FFFF, #0080FF)",
    maxQuality: "FLAC 24-bit/192kHz",
  },
  {
    id: "qobuz",
    label: "Qobuz",
    color: "#2C8C99",
    gradient: "linear-gradient(135deg, #2C8C99, #0A6670)",
    maxQuality: "FLAC 24-bit/192kHz",
  },
  {
    id: "deezer",
    label: "Deezer",
    color: "#A238FF",
    gradient: "linear-gradient(135deg, #A238FF, #7C1FCC)",
    maxQuality: "FLAC 16-bit/44.1kHz",
  },
];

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
