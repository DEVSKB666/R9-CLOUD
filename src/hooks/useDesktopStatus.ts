import { isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { call, isUiPreview } from "../lib/api";
import { configureUpdates } from "../lib/updates";

type Announcement = {
  id: string;
  title: string;
  body: string;
  createdAt: number;
  kind: "announcement" | "maintenance" | "update";
};

type DesktopStatus = {
  maintenance: { enabled: boolean; message: string };
  supportEmail: string;
  announcements: Announcement[];
  /** How the cloud service is doing: "degraded" when a core service on the server is down. */
  serviceStatus?: "ok" | "degraded" | "maintenance";
  /** Channel, minimum version and newest release the Admin manages. */
  updates?: { channel: string; minimumVersion: string; latest: { version: string; notes: string; publishedAt: string } | null };
  /** Feature switches the Admin turns on and off without a new release. */
  flags?: Record<string, boolean>;
  /** The assistant can answer now: switched on in the Admin and within today's limit. */
  aiChat?: boolean;
  /** The assistant may search the web and read pages. */
  aiWeb?: boolean;
  /** The assistant may make pictures (an image model is chosen in the Admin). */
  aiImages?: boolean;
};

const READ_UNTIL = "r9.desktop-announcements.read-until";
const LAST_STATUS = "r9.desktop-status";
/** Announcements and switches change rarely; focus brings a fresh copy sooner. */
const REFRESH_MS = 3 * 60_000;

function valid(value: unknown): value is DesktopStatus {
  const v = value as DesktopStatus | null;
  return !!v && Array.isArray(v.announcements) && !!v.maintenance;
}

/** The last status the server sent, so a launch without internet still knows it. */
function lastStatus(): DesktopStatus | null {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(LAST_STATUS) ?? "null");
    return valid(value) ? value : null;
  } catch {
    return null;
  }
}

export function useDesktopStatus() {
  const [status, setStatus] = useState<DesktopStatus | null>(lastStatus);
  const [readUntil, setReadUntil] = useState(() => Number(localStorage.getItem(READ_UNTIL)) || 0);
  const latest = useRef<Announcement[]>([]);

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let inFlight = false;
    const refresh = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        const value = await call<DesktopStatus>("remote_request", { method: "GET", path: "/v1/desktop-status", body: null });
        if (active && valid(value)) {
          latest.current = value.announcements;
          setStatus(value);
          configureUpdates(value.updates);
          try {
            localStorage.setItem(LAST_STATUS, JSON.stringify(value));
          } catch {
            // Storage full: the next launch asks the server again.
          }
        }
      } catch {
        // The last known announcement list remains available during a disconnect.
      } finally {
        inFlight = false;
      }
    };
    const cached = lastStatus();
    if (cached) {
      latest.current = cached.announcements;
      configureUpdates(cached.updates);
    }
    void refresh();
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void refresh();
    }, REFRESH_MS);
    window.addEventListener("focus", refresh);
    return () => {
      active = false;
      window.clearInterval(timer);
      window.removeEventListener("focus", refresh);
    };
  }, []);

  const markAnnouncementsRead = useCallback(() => {
    const newest = Math.max(0, ...latest.current.map((announcement) => announcement.createdAt));
    if (!newest) return;
    setReadUntil((previous) => Math.max(previous, newest));
    const stored = Number(localStorage.getItem(READ_UNTIL)) || 0;
    localStorage.setItem(READ_UNTIL, String(Math.max(stored, newest)));
  }, []);

  return {
    maintenance: status?.maintenance,
    supportEmail: status?.supportEmail,
    serviceStatus: status?.serviceStatus ?? "ok",
    flags: status?.flags ?? {},
    aiChat: isUiPreview || status?.aiChat === true,
    aiWeb: isUiPreview || status?.aiWeb === true,
    aiImages: isUiPreview || status?.aiImages === true,
    announcements: (status?.announcements ?? []).map((announcement) => ({
      ...announcement,
      read: announcement.createdAt <= readUntil,
    })),
    markAnnouncementsRead,
  };
}
