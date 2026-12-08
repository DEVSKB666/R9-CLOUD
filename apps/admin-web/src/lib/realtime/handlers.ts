import type { QueryClient, QueryKey } from "@tanstack/react-query";
import type { AdminEvent } from "./client";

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
  billing: ["billing"] as const,
  artists: ["artists"] as const,
  securityMonitoring: ["security-monitoring"] as const,
};

/** Which cached views an event makes stale. Exported for tests. */
export function staleKeys(event: Pick<AdminEvent, "type" | "resourceType">): QueryKey[] {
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
    case "billing.updated":
      return [keys.billing, keys.accounts];
    case "security.alert":
      return [keys.securityMonitoring];
    case "service.health.changed":
      return [keys.system, keys.overview];
    default:
      return [];
  }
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
