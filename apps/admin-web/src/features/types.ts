/** Response types for the Admin Web endpoints (crates/server/src/admin_modules.rs, monitor.rs, admin.rs). */

export type Health = "operational" | "degraded" | "offline" | "maintenance" | "unknown";

export interface Period {
  value: number;
  previous: number;
}

export interface ApiSummary {
  windowMinutes: number;
  requestsPerMinute: number;
  errorRate: number | null;
  p50Ms: number | null;
  p95Ms: number | null;
}

export interface Overview {
  range: { from: number; to: number };
  users: { total: number; active: number; pending: number; suspended: number; online: number; new: Period; activeInRange: Period };
  sessions: { active: number; streaming: number };
  catalog: { samples: number; publishedSamples: number; packs: number; publishedPacks: number; storedBytes: number };
  usage: { streams: Period; downloads: Period; logins: Period; dataSince: number | null };
  jobs: { failed: number; queued: number };
  api: ApiSummary;
}

export interface HostSample {
  cpuPercent: number | null;
  cpus: number;
  load: number[] | null;
  memory: { totalBytes: number; usedBytes: number } | null;
  disk: { totalBytes: number; usedBytes: number; path: string } | null;
  network: { rxBytesPerSec: number | null; txBytesPerSec: number | null };
  uptimeSec: number | null;
  sampledAt: number;
}

export interface ServiceState {
  name: string;
  status: Health;
  lastBeat: number | null;
  ageMs: number | null;
  startedAt?: number;
  instance?: string;
  gitSha?: string;
  note?: string;
}

export interface SystemSnapshot {
  status: Health;
  maintenance: boolean;
  host: HostSample | null;
  checks: { name: string; status: Health; latencyMs: number | null; note?: string }[];
  services: ServiceState[];
  api: ApiSummary;
  checkedAt: number;
  thresholds: { staleMs: number; offlineMs: number };
}

export interface MetricPoint {
  at: number;
  requests: number;
  errors: number;
  p50Ms: number;
  p95Ms: number;
}

export interface Job {
  id: string;
  kind: string;
  state: "queued" | "retry" | "failed" | "complete" | "cancelled" | "running";
  attempts: number;
  nextAttempt: number;
  error: string;
  payload: string;
  leaseExpiresAt: number | null;
}

export interface JobStats {
  kinds: { kind: string; states: Record<string, number> }[];
  running: number;
}

export interface Account {
  id: string;
  email: string;
  status: "active" | "pending" | "suspended";
  createdAt: number;
  staffRole: string | null;
  credits: number;
  lastSeenAt: number | null;
  activeSessions: number;
}

export interface AccountDetail {
  account: { id: string; email: string; status: string; createdAt: number; credits: number; staffRole: string | null; licenses: number };
  sessions: { id: string; clientKind: string; platform: string; userAgent: string; createdAt: number | null; lastSeenAt: number | null; expiresAt: number; mfa: boolean }[];
  signIns: { kind: string; ok: boolean; clientKind: string; platform: string; detail: string; createdAt: number }[];
  activity: { kind: string; sampleId: string; sampleName: string | null; createdAt: number }[];
}

export interface Analytics {
  range: { from: number; to: number };
  series: { date: number; activeUsers: number; streams: number; downloads: number; logins: number; newUsers: number }[];
  monthlyActiveUsers: number;
  topSamples: { id: string; name: string | null; streams: number; downloads: number }[];
  topPacks: { id: string; name: string | null; streams: number; downloads: number }[];
  platforms: { key: string; users: number }[];
  countries: { key: string; users: number }[];
  dataSince: number | null;
}

export interface Notification {
  id: string;
  kind: string;
  severity: "info" | "warning" | "critical";
  title: string;
  body: string;
  resourceType: string;
  resourceId: string;
  createdAt: number;
  readAt: number | null;
}

export interface SettingsResponse {
  settings: {
    general: { siteName: string; supportEmail: string };
    branding: { productName: string; accent: string };
    maintenance: { enabled: boolean; message: string };
    storage: { quotaBytes: number };
    notifications: { failedJobs: boolean; serviceDown: boolean; backupFailures: boolean; storageWarningPercent: number; discord: boolean };
    flags: { plugins: boolean; backups: boolean; analytics: boolean; releases: boolean; billing: boolean };
    updates: { defaultChannel: "stable" | "beta"; minimumVersion?: string };
    "packs.featured": { ids: string[] };
    ai: {
      model: string; genre: boolean; covers: boolean; sounds: boolean; descriptions: boolean; artists: boolean; search: boolean; chat: boolean; collections: boolean; digest: boolean; dailyLimit: number;
      /** The assistant may search the web and read pages, and make pictures. */
      webSearch: boolean; images: boolean;
      /** A 9router model or provider per job; empty lets the server choose. */
      answerModel: string; plannerModel: string; verifierModel: string; searchModel: string; fetchModel: string; imageModel: string;
    };
  };
  server: {
    authentication: { provider: string; adminWebSignIn: boolean; publicSignUp: boolean; accessTokenSeconds: number; adminSessionHours: number };
    streaming: { fullStream: boolean; previews: boolean; mediaUrl: string };
    realtime: { transport: string; replayDays: number; heartbeatSeconds: number };
    billing: { enabled: boolean; mode: string };
    storage: { originals: boolean; previews: boolean };
    discord?: { configured: boolean; source: "admin" | "env" | null };
  };
}

export interface BackupRun {
  id: string;
  startedAt: number;
  finishedAt: number;
  ok: boolean;
  sizeBytes: number;
  snapshotId: string;
  error: string;
  host: string;
}

export interface Backups {
  status: "ok" | "failed" | "overdue" | "unknown";
  lastRun: BackupRun | null;
  lastSuccess: BackupRun | null;
  runs: BackupRun[];
}

export interface Release {
  id: number;
  tag: string;
  name: string | null;
  channel: "stable" | "beta";
  draft: boolean;
  publishedAt: string | null;
  createdAt: string;
  changelog: string | null;
  url: string;
  assets: { name: string; os: string; arch: string; bytes: number; downloads: number; url: string; signature: boolean }[];
}

export interface Releases {
  repo: string;
  releases: Release[];
  manifest: { version: string; pubDate: string; notes: string; platforms: { target: string; signed: boolean; url: string }[] } | null;
  canPublish: boolean;
  fetchedAt: number;
  defaultChannel?: "stable" | "beta";
  /** Set in Settings: older apps must update before they are used. */
  minimumVersion?: string;
  /** What each channel hands out right now. */
  delivery?: { stable: ReleaseDelivery | null; beta: ReleaseDelivery | null };
  /** Installations seen in the last 30 days, by version. */
  installs?: AppInstalls[];
}

export interface ReleaseDelivery {
  version: string;
  publishedAt: string;
}

export interface AppInstalls {
  version: string;
  target: string;
  channel: "stable" | "beta";
  installs: number;
  lastSeen: number;
}

export interface PluginVersion {
  id: string;
  version: string;
  format: "vst2" | "vst3" | "au" | "clap";
  os: "windows" | "macos";
  arch: "x64" | "arm64" | "universal";
  bytes: number;
  sha256: string;
  compatStatus: "untested" | "compatible" | "issues" | "incompatible";
  notes: string;
  stored: boolean;
  createdAt: number;
}

export interface Plugin {
  id: string;
  name: string;
  vendor: string;
  description: string;
  status: "draft" | "published" | "archived";
  updatedAt: number;
  versions: PluginVersion[];
}

export interface StorageProvider {
  id: string;
  name: string;
  role: string;
  configured: boolean;
  bucket?: string;
  cdn?: string;
  objects: number;
  bytes: number | null;
}

export interface StorageSummary {
  providers: StorageProvider[];
  quotaBytes: number | null;
  usedBytes: number;
  localDisk: { totalBytes: number; usedBytes: number } | null;
  cdnHealth: { status: string; note: string };
  orphanDetection: { available: boolean; note: string };
  signedUrlTtlSeconds: Record<string, number>;
}

export interface LibraryIssueSummary {
  duplicateGroups: number;
  failedProcessing: number;
  corrupt: number;
  missingSource: number;
}

/* ---------------------------------------------------------------- project library */

export type ProjectStatus = "uploading" | "processing" | "ready" | "failed";

export interface Project {
  id: string;
  title: string;
  slug: string;
  category: string;
  coverObjectKey: string | null;
  coverUrl: string | null;
  daw: string;
  dawVersion: string;
  bpm: number | null;
  key: string | null;
  bytes: number;
  assetCount: number;
  sampleCount: number;
  pluginCount: number;
  status: ProjectStatus;
  favorite: boolean;
  error: string;
  createdAt: number;
  updatedAt: number;
}

export interface ProjectDetail extends Project {
  downloadUrl: string | null;
  shareToken: string | null;
  shareUrl: string | null;
}

export type ProjectAssetKind = "sample" | "preset" | "flp" | "midi" | "image" | "other";

export interface ProjectAsset {
  id: string;
  kind: ProjectAssetKind;
  filename: string;
  entryPath: string;
  folderPath: string;
  bytes: number;
  plugin: string;
  instrument: string;
  soundTypes: string[];
  genres: string[];
  duration: number | null;
  /** The sample's own tempo and key, when it has them (loops do, one-shots rarely). */
  bpm?: number | null;
  key?: string | null;
  previewState: string;
  previewUrl: string | null;
  /** Base64 of the legacy min/max envelope: one (i8 low, i8 high) pair per bin. */
  waveform?: string;
}

export interface ProjectPlugin {
  pluginKey: string;
  displayName: string;
  kind: string;
  source: string;
  assetCount: number;
  iconState: string;
  iconUrl: string | null;
}
