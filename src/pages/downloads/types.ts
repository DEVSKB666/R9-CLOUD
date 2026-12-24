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
  /** A live stream cannot be downloaded. */
  live?: boolean;
  /** The streaming app whose link led to this match. */
  matched_from?: StreamingService | null;
}

/** Download status. */
export type DownloadStatus =
  | "queued"
  | "downloading"
  | "converting"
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
  speed?: number | null;
  eta_secs?: number | null;
  order: number;
  output_path?: string | null;
  error?: string | null;
  format?: string;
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
  thumbnail?: string | null;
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
  category: "music" | "video";
}

/** All supported services with their display info. */
export const SERVICES: ServiceMeta[] = [
  // ── Music ──
  { id: "youtube", label: "YouTube", color: "#FF0000", category: "music" },
  { id: "youtube_music", label: "YouTube Music", color: "#FF0000", category: "music" },
  { id: "soundcloud", label: "SoundCloud", color: "#FF5500", category: "music" },
  { id: "bandcamp", label: "Bandcamp", color: "#1DA0C3", category: "music" },
  { id: "spotify", label: "Spotify", color: "#1DB954", category: "music" },
  { id: "apple_music", label: "Apple Music", color: "#FC3C44", category: "music" },
  { id: "tidal", label: "Tidal", color: "#00FFFF", category: "music" },
  { id: "qobuz", label: "Qobuz", color: "#2C8C99", category: "music" },
  { id: "deezer", label: "Deezer", color: "#A238FF", category: "music" },
  // ── Video ──
  { id: "tiktok", label: "TikTok", color: "#00F2EA", category: "video" },
  { id: "instagram", label: "Instagram", color: "#E4405F", category: "video" },
  { id: "twitter", label: "Twitter/X", color: "#1DA1F2", category: "video" },
  { id: "facebook", label: "Facebook", color: "#1877F2", category: "video" },
  { id: "reddit", label: "Reddit", color: "#FF4500", category: "video" },
  { id: "twitch", label: "Twitch", color: "#9146FF", category: "video" },
  { id: "vimeo", label: "Vimeo", color: "#1AB7EA", category: "video" },
  { id: "dailymotion", label: "Dailymotion", color: "#0066DC", category: "video" },
  { id: "bilibili", label: "Bilibili", color: "#00A1D6", category: "video" },
];

export const MUSIC_SERVICES = SERVICES.filter((s) => s.category === "music");
export const VIDEO_SERVICES = SERVICES.filter((s) => s.category === "video");

/** Services that fall back to YouTube when no extension is installed. */
export const MATCHED_SERVICES: StreamingService[] = ["spotify", "apple_music", "tidal", "qobuz", "deezer"];

/** Services that can be searched directly (yt-dlp search). */
export const YT_SEARCHABLE: StreamingService[] = ["youtube", "soundcloud"];

/** All music services that support direct search when extensions are present. */
export const ALL_MUSIC_SOURCES: StreamingService[] = ["youtube", "youtube_music", "soundcloud", "bandcamp", "spotify", "apple_music", "tidal", "qobuz", "deezer"];

/** Extension info returned by the backend. */
export interface ExtensionInfo {
  extensions: { id: string; name: string; version: string; kind: string; services: string[]; has_executable: boolean }[];
  services: string[];
  flacora_home: string;
}

/** Sites that ask for a login before showing a post. */
export const LOGIN_SERVICES: StreamingService[] = ["reddit", "vimeo"];

export function getServiceMeta(id: StreamingService): ServiceMeta {
  return SERVICES.find((s) => s.id === id) ?? { id: "other", label: "Web", color: "#8f89b3", category: "video" };
}

const HOSTS: [string, StreamingService][] = [
  ["music.youtube.com", "youtube_music"], ["youtube.com", "youtube"], ["youtu.be", "youtube"],
  ["soundcloud.com", "soundcloud"], ["bandcamp.com", "bandcamp"], ["spotify.com", "spotify"], ["spotify.link", "spotify"],
  ["music.apple.com", "apple_music"], ["tidal.com", "tidal"], ["qobuz.com", "qobuz"], ["deezer.com", "deezer"],
  ["tiktok.com", "tiktok"], ["instagram.com", "instagram"], ["twitter.com", "twitter"], ["x.com", "twitter"],
  ["facebook.com", "facebook"], ["fb.watch", "facebook"], ["reddit.com", "reddit"], ["redd.it", "reddit"],
  ["twitch.tv", "twitch"], ["vimeo.com", "vimeo"], ["dailymotion.com", "dailymotion"], ["dai.ly", "dailymotion"],
  ["bilibili.com", "bilibili"], ["b23.tv", "bilibili"],
];

/** The service of a pasted link, or null when the text is not a link. */
export function linkService(text: string): StreamingService | null {
  if (!/^https?:\/\/\S+$/i.test(text.trim())) return null;
  try {
    const host = new URL(text.trim()).hostname.toLowerCase();
    return HOSTS.find(([h]) => host === h || host.endsWith(`.${h}`))?.[1] ?? "other";
  } catch {
    return null;
  }
}

/** What to tell the user about a failed download (a key for `t`). */
export function explainError(raw: string): string {
  const has = (...parts: string[]) => parts.some((p) => raw.toLowerCase().includes(p.toLowerCase()));
  if (has("TRACK_LINK_ONLY")) return "This link is not a single song. Open the song itself and copy its link.";
  if (has("LIVE_STREAM")) return "This is a live stream, so it has no finished file to download.";
  if (has("private video", "log in", "logged-in", "login", "sign in", "cookies", "authentication", "registered users"))
    return "This post is private or the site asks for a login, so it cannot be downloaded.";
  if (has("not available in your", "geo", "blocked it")) return "This is not available in your country.";
  if (has("unavailable", "is not available", "404", "removed", "No song at this link", "does not exist")) return "Nothing was found at this link. It may have been deleted.";
  if (has("No space left", "os error 112", "not enough space")) return "The disk is full. Free up space, then try again.";
  if (has("Permission denied", "Access is denied", "os error 5")) return "R9-CLOUD cannot write to this folder. Choose another download folder.";
  if (has("403", "429")) return "The site refused the download for now. Wait a moment, then try again.";
  if (has("timed out", "in time", "stopped answering", "connect", "resolve", "error sending request", "getaddrinfo"))
    return "The internet connection was interrupted. Check it, then try again.";
  if (has("Unsupported URL")) return "This site is not supported.";
  return "The download did not work. Try again, or pick another result.";
}

/** Seconds as m:ss, or h:mm:ss. */
export function formatDuration(secs?: number | null): string {
  if (!secs) return "";
  const s = Math.round(secs);
  const mm = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${String(mm).padStart(2, "0")}:${ss}` : `${mm}:${ss}`;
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
  return `${size.toFixed(unit ? 1 : 0)} ${units[unit]}`;
}

/** "5 minutes ago" in the app's language. */
export function formatRelativeTime(isoDate: string, language: string, now = Date.now()): string {
  const secs = (new Date(isoDate).getTime() - now) / 1000;
  const say = new Intl.RelativeTimeFormat(language, { numeric: "auto" });
  if (secs > -60) return say.format(0, "minute");
  if (secs > -3600) return say.format(Math.round(secs / 60), "minute");
  if (secs > -86400) return say.format(Math.round(secs / 3600), "hour");
  if (secs > -7 * 86400) return say.format(Math.round(secs / 86400), "day");
  return new Date(isoDate).toLocaleDateString(language);
}
