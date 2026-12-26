export interface WaveformSummary {
  peaks: string;
  frames: number;
  rate: number;
  lanes: number;
  version: string;
}

export interface Sample {
  id: string;
  name: string;
  filename: string;
  pack: string;
  packId: string;
  packSeriesId?: string;
  packSeriesName?: string;
  packProduct?: string;
  folderPath?: string;
  categories?: string[];
  instrument: string;
  genre: string;
  kind: string;
  bpm: number | null;
  key: string | null;
  duration: number;
  sampleRate: number;
  channels: number;
  bytes: number;
  tags: string[];
  waveform: number[];
  waveformEnvelope?: string;
  waveformV3?: WaveformSummary;
  waveformDuration?: number;
  features: number[];
  favorite: boolean;
  source: string;
  localAvailable: boolean;
  ready: boolean;
  color: string;
  cloudState: string;
  analysisState?: "pending" | "ready" | "failed";
  createdAt: number;
  coverAssetId?: string | null;
  categoryIds?: string[];
}
export interface Query {
  text: string;
  pack?: string;
  hideDemo?: boolean;
  instrument?: string;
  genre?: string;
  kind?: string;
  key?: string;
  keyRoot?: string;
  keyMode?: string;
  tag?: string;
  /** Sound types that must match ("kick") and must not ("−kick"), Splice-style. */
  types?: string[];
  excludeTypes?: string[];
  folderPath?: string;
  downloaded?: boolean;
  bpmMin?: number;
  bpmMax?: number;
  /** Fit a project: its tempo, how many BPM away, half/double time, and its key. */
  matchBpm?: number;
  matchRange?: number;
  matchHalfDouble?: boolean;
  matchKey?: string;
  favorites?: boolean;
  collectionId?: string;
  /** Only these sounds: a featured collection from the server. */
  ids?: string[];
  categoryId?: string;
  sort?: string;
  limit?: number;
  offset: number;
}
export interface SearchResult {
  samples: Sample[];
  total: number;
}
export interface Stats {
  samples: number;
  favorites: number;
  packs: number;
  totalBytes: number;
  vaultBytes: number;
  cacheBytes: number;
  stagingBytes?: number;
  freeBytes: number;
  vaultPath: string;
  demoSamples: number;
}
export type PlaybackIssue = "output" | "auth" | "access" | "service" | "network" | "timeout" | "media" | "driveAuthorization" | "sourceMissing" | "archiveNeedsIndex" | "unknown";
export interface Playback {
  requestId?: number;
  state?: "connecting" | "buffering" | "seeking" | "playing" | "paused" | "ended" | "error";
  bufferedSeconds?: number;
  underruns?: number;
  firstAudioMs?: number | null;
  seekAudioMs?: number | null;
  playing: boolean;
  looping: boolean;
  position: number;
  duration: number;
  volume: number;
  sampleId: string;
  error: string | null;
  errorKind?: PlaybackIssue | null;
}
/** How the sample library lays its sounds out. */
export type SampleView = "list" | "compact" | "gallery" | "folder";
export interface Settings {
  reduceMotion: boolean;
  reduceTransparency: boolean;
  language: "th" | "en";
  theme: "dark" | "light" | "system";
  density: "comfortable" | "compact";
  sampleView: SampleView;
  textScale: number;
  autoplay: boolean;
  keyboardShortcuts: boolean;
  showDemoSounds: boolean;
  apiUrl: string;
  supabaseUrl: string;
  supabaseAnonKey: string;
  driveClientId: string;
  driveClientSecret: string;
  cacheLimitGb: number;
  minFreeGb: number;
  autoPrepare: boolean;
  analysisPaused: boolean;
}
export interface Session {
  authenticated: boolean;
  isOwner: boolean;
  role: "guest" | "customer" | "owner";
  credits: number;
  accessStatus?: "active" | "pending" | "suspended";
  email?: string;
  userId?: string;
  /** Google display name, when the account has one. */
  name?: string;
  /** Google avatar URL (lh3.googleusercontent.com), loaded via useLocalImage. */
  picture?: string;
  error?: string;
}

/** An account this computer has signed in with, for the one-tap sign-in list. */
export interface KnownAccount {
  email: string;
  name?: string;
  picture?: string;
  lastLogin: number;
}
export type Page = "library" | "favorites" | "packs" | "artists" | "presets" | "midi" | "settings" | "stems" | "chords" | "studio" | "projects" | "downloads";
export interface Preset {
  id: string;
  name: string;
  filename: string;
  pack: string;
  packId: string;
  tags: string[];
  ready: boolean;
  coverAssetId: string | null;
  assetKind: "preset";
  daw: "fl-studio";
  presetType: "mixer" | "channel" | "unknown";
  savedWithFlVersion: string | null;
  pluginChain: {
    slot: number;
    name: string;
    internalName: string;
    pluginKind: "built-in" | "external" | "unknown";
  }[];
  inspectionStatus: "complete" | "partial" | "unsupported" | "uninspected";
  requiredPlugins: string[];
  emptySlots?: number[];
  cloudState: "available" | "removed";
  size: number;
  version: string;
}
export interface Notice {
  message: string;
  error: boolean;
}
