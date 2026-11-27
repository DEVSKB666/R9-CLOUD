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
  favorites?: boolean;
  collectionId?: string;
  categoryId?: string;
  sort?: string;
  limit?: number;
  offset: number;
}
export interface SearchResult {
  samples: Sample[];
  total: number;
}
export interface Collection {
  id: string;
  name: string;
  count: number;
  color: string;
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
export interface RenderSpec {
  tempo: number | null;
  semitones: number;
  gain: number;
  reverse: boolean;
}
export interface Prepared {
  sampleId: string;
  path: string;
  sha256: string;
  bytes: number;
  duration: number;
  spec: RenderSpec;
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
export interface ImportProgress {
  running: boolean;
  scanned: number;
  imported: number;
  skipped: number;
  failed: number;
  current: string;
  error?: string;
}
export interface StackTrack {
  sampleId: string;
  volume: number;
  muted: boolean;
  solo: boolean;
  semitones: number;
}
export interface Stack {
  name: string;
  tempo: number;
  key: string;
  bars: number;
  tracks: StackTrack[];
}
export interface Settings {
  reduceMotion: boolean;
  reduceTransparency: boolean;
  language: "th" | "en";
  theme: "dark" | "light" | "system";
  density: "comfortable" | "compact";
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
  error?: string;
}
export type Page = "library" | "favorites" | "packs" | "artists" | "presets" | "midi" | "settings" | "admin" | "stems";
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
