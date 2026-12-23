import type { QueryClient, QueryKey } from "@tanstack/react-query";
import type { AdminEvent } from "./client";
import { pushLive, toLivePoint } from "./live";
import { pushServer, type ServerPayload } from "./server-live";

/** Query key roots used by the feature modules. */
export const keys = {
  me: ["me"] as const,
  overview: ["overview"] as const,
  system: ["system"] as const,
  metrics: ["metrics"] as const,
  jobs: ["jobs"] as const,
  jobStats: ["jobs", "stats"] as const,
  accounts: ["accounts"] as const,
  packs: ["packs"] as const,
  library: ["library"] as const,
  sources: ["sources"] as const,
  storage: ["storage"] as const,
  analytics: ["analytics"] as const,
  notifications: ["notifications"] as const,
  audit: ["audit"] as const,
  members: ["members"] as const,
  sessions: ["sessions"] as const,
  settings: ["settings"] as const,
  backups: ["backups"] as const,
  releases: ["releases"] as const,
  plugins: ["plugins"] as const,
  projects: ["projects"] as const,
  billing: ["billing"] as const,
  artists: ["artists"] as const,
  securityMonitoring: ["security-monitoring"] as const,
};

/** Which cached views an event makes stale. Exported for tests. */
export function staleKeys(event: Pick<AdminEvent, "type" | "resourceType"> & { payload?: unknown }): QueryKey[] {
  switch (event.type) {
    case "audit.created":
    case "audit.exported":
      return [keys.audit];
    case "user.updated":
    case "session.ended":
      return [keys.accounts, keys.sessions, keys.overview];
    case "staff.updated":
      return [keys.members, keys.accounts, keys.me];
    case "pack.updated":
      return [keys.packs, keys.library, keys.overview];
    case "artist.updated":
      return [keys.artists, keys.packs];
    case "ai.updated":
      return [["ai"], keys.packs, keys.artists, keys.library];
    case "source.updated":
      return [keys.sources, keys.library];
    case "job.updated":
    case "job.failed":
    case "job.completed":
      return [keys.jobs, keys.library, keys.overview];
    case "storage.updated":
      return [keys.storage];
    case "settings.updated":
      return [keys.settings, keys.system, keys.me, keys.releases, keys.plugins, keys.analytics, keys.backups];
    case "notification.created":
    case "notification.updated":
      return [keys.notifications];
    case "backup.updated":
      return [keys.backups];
    case "release.updated":
      return [keys.releases];
    case "plugin.updated":
      return [keys.plugins];
    case "project.updated":
      return [keys.projects, keys.overview];
    case "billing.updated":
      return [keys.billing, keys.accounts];
    case "security.alert":
      return [keys.securityMonitoring];
    case "service.health.changed":
      return [keys.system, keys.overview];
    case "data.changed":
      return areaKeys((event as { payload?: { areas?: string[] } }).payload?.areas ?? []);
    default:
      return [];
  }
}

/** Views to refetch when the server reports that an area of data changed. */
export function areaKeys(areas: string[]): QueryKey[] {
  const map: Record<string, QueryKey[]> = {
    catalog: [keys.library, keys.packs, keys.overview, keys.storage],
    packs: [keys.packs, keys.overview],
    metadata: [keys.library, keys.packs],
    users: [keys.accounts, keys.overview, keys.analytics],
    usage: [keys.analytics, keys.overview],
    uploads: [keys.library, keys.storage],
  };
  const out = new Map<string, QueryKey>();
  for (const a of areas) for (const k of map[a] ?? []) out.set(JSON.stringify(k), k);
  return [...out.values()];
}

/**
 * Apply events to the cache. Live metrics and queue counts are written in place;
 * everything else marks only the affected views stale, coalesced per frame so a
 * burst of events causes one refetch per view.
 */
export function createEventHandler(client: QueryClient) {
  const pending = new Map<string, QueryKey>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  const flush = () => {
    timer = null;
    for (const key of pending.values()) void client.invalidateQueries({ queryKey: key });
    pending.clear();
  };
  return {
    event(event: AdminEvent) {
      if (event.type === "metrics.updated") {
        client.setQueryData(keys.metrics, event.payload);
        pushLive(toLivePoint(event.payload as Parameters<typeof toLivePoint>[0]));
        return;
      }
      if (event.type === "server.updated") {
        pushServer(event.payload as ServerPayload);
        return;
      }
      if (event.type === "job.stats") {
        client.setQueryData(["jobs", "live-stats"], event.payload);
        return;
      }
      for (const key of staleKeys(event)) pending.set(JSON.stringify(key), key);
      if (pending.size && !timer) timer = setTimeout(flush, 250);
    },
    resync() {
      void client.invalidateQueries();
    },
  };
}
