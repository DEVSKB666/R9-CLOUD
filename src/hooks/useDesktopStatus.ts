import { isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { call } from "../lib/api";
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
};

const READ_UNTIL = "r9.desktop-announcements.read-until";

export function useDesktopStatus() {
  const [status, setStatus] = useState<DesktopStatus | null>(null);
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
        if (active && Array.isArray(value.announcements) && value.maintenance) {
          latest.current = value.announcements;
          setStatus(value);
          configureUpdates(value.updates);
        }
      } catch {
        // The last known announcement list remains available during a disconnect.
      } finally {
        inFlight = false;
      }
    };
    void refresh();
    const timer = window.setInterval(refresh, 30_000);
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
    announcements: (status?.announcements ?? []).map((announcement) => ({
      ...announcement,
      read: announcement.createdAt <= readUntil,
    })),
    markAnnouncementsRead,
  };
}
