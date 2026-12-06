import { SseParser } from "./sse";

export type RealtimeStatus = "connecting" | "live" | "reconnecting" | "polling" | "offline";

export interface AdminEvent {
  id: number | null;
  type: string;
  resourceType: string;
  resourceId: string;
  payload: unknown;
  createdAt: number;
}

export type RealtimeMessage = { kind: "event"; event: AdminEvent } | { kind: "resync" } | { kind: "status"; status: RealtimeStatus; lastEventAt: number | null };

type Listener = (message: RealtimeMessage) => void;

const CHANNEL = "r9a-realtime";
const LOCK = "r9a-realtime-leader";
const STALE_MS = 45_000;
const POLL_MS = 15_000;

/** Exponential backoff with jitter, capped at 30 s. */
export function backoff(attempt: number, random = Math.random): number {
  const base = Math.min(30_000, 1000 * 2 ** Math.min(attempt, 5));
  return Math.round(base / 2 + (base / 2) * random());
}

/** Remembers the last N event ids so a replayed or duplicated event is applied once. */
export class Dedupe {
  private seen = new Set<number>();
  private order: number[] = [];
  constructor(private capacity = 2000) {}
  fresh(id: number | null): boolean {
    if (id === null) return true;
    if (this.seen.has(id)) return false;
    this.seen.add(id);
    this.order.push(id);
    if (this.order.length > this.capacity) this.seen.delete(this.order.shift()!);
    return true;
  }
}

/**
 * One connection per browser: the tab holding the Web Lock streams from
 * /api/realtime and rebroadcasts to other tabs over BroadcastChannel. When the
 * leader closes, another tab takes the lock and resumes from the last id.
 */
export class RealtimeClient {
  private listeners = new Set<Listener>();
  private channel: BroadcastChannel | null = null;
  private dedupe = new Dedupe();
  private stopped = false;
  private abort: AbortController | null = null;
  private lastId: number | null = null;
  private status: RealtimeStatus = "connecting";
  private lastEventAt: number | null = null;
  private releaseLock: (() => void) | null = null;
  private pollTimer: ReturnType<typeof setInterval> | null = null;

  start() {
    if (typeof window === "undefined") return;
    this.channel = "BroadcastChannel" in window ? new BroadcastChannel(CHANNEL) : null;
    this.channel?.addEventListener("message", (e: MessageEvent<RealtimeMessage & { lastId?: number | null }>) => {
      const message = e.data;
      if (message.kind === "event" && message.event.id !== null) this.lastId = Math.max(this.lastId ?? 0, message.event.id);
      this.deliver(message, false);
    });
    if ("locks" in navigator) {
      void navigator.locks.request(LOCK, { mode: "exclusive" }, () => {
        if (this.stopped) return;
        return new Promise<void>((release) => {
          this.releaseLock = release;
          void this.lead();
        });
      });
    } else {
      void this.lead();
    }
  }

  stop() {
    this.stopped = true;
    this.abort?.abort();
    this.channel?.close();
    this.releaseLock?.();
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    listener({ kind: "status", status: this.status, lastEventAt: this.lastEventAt });
    return () => this.listeners.delete(listener);
  }

  private deliver(message: RealtimeMessage, broadcast: boolean) {
    if (message.kind === "event" && !this.dedupe.fresh(message.event.id)) return;
    if (message.kind === "status") {
      this.status = message.status;
      this.lastEventAt = message.lastEventAt;
    }
    if (message.kind === "event") this.lastEventAt = Date.now();
    if (broadcast) this.channel?.postMessage(message);
    for (const listener of this.listeners) listener(message);
  }

  private stopPolling() {
    if (this.pollTimer) clearInterval(this.pollTimer);
    this.pollTimer = null;
  }

  private setStatus(status: RealtimeStatus) {
    if (status === "live") this.stopPolling();
    if (status === this.status) return;
    this.deliver({ kind: "status", status, lastEventAt: this.lastEventAt }, true);
  }

  private async lead() {
    let attempt = 0;
    let first = true;
    while (!this.stopped) {
      const outcome = await this.connect(first);
      first = false;
      if (outcome === "unauthenticated") {
        window.location.assign(`/login?expired=1&next=${encodeURIComponent(location.pathname)}`);
        return;
      }
      if (outcome === "forbidden") {
        this.setStatus("offline");
        return;
      }
      if (outcome === "reauth") {
        attempt = 0;
        continue;
      }
      if (outcome === "healthy-close") attempt = 0;
      else attempt++;
      if (attempt >= 3 && !this.pollTimer) {
        this.setStatus("polling");
        void this.poll();
        this.pollTimer = setInterval(() => void this.poll(), POLL_MS);
      } else if (!this.pollTimer) {
        this.setStatus("reconnecting");
      }
      await sleep(backoff(attempt));
    }
    this.stopPolling();
  }

  /** Returns why the stream ended. */
  private async connect(first: boolean): Promise<"unauthenticated" | "forbidden" | "reauth" | "healthy-close" | "error"> {
    this.abort = new AbortController();
    const headers: Record<string, string> = { accept: "text/event-stream" };
    if (this.lastId !== null) headers["last-event-id"] = String(this.lastId);
    let response: Response;
    try {
      response = await fetch("/api/realtime", { headers, cache: "no-store", credentials: "same-origin", signal: this.abort.signal });
    } catch {
      return "error";
    }
    if (response.status === 401) return "unauthenticated";
    if (response.status === 403) return "forbidden";
    if (!response.ok || !response.body) return "error";
    const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
    const parser = new SseParser();
    let lastByte = Date.now();
    let ready = false;
    const watchdog = setInterval(() => {
      if (Date.now() - lastByte > STALE_MS) this.abort?.abort();
    }, 5000);
    try {
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return ready ? "healthy-close" : "error";
        lastByte = Date.now();
        for (const frame of parser.push(value)) {
          const id = frame.id !== null && /^\d+$/.test(frame.id) ? Number(frame.id) : null;
          switch (frame.event) {
            case "hello":
              // A fresh start or a reconnect without history: views must refetch (not on first load).
              if (!first) this.deliver({ kind: "resync" }, true);
              this.lastId = id;
              ready = true;
              this.setStatus("live");
              break;
            case "resync":
              this.lastId = id;
              this.deliver({ kind: "resync" }, true);
              break;
            case "ready":
              ready = true;
              this.setStatus("live");
              break;
            case "reauth":
              return "reauth";
            default: {
              let parsed: AdminEvent;
              try {
                parsed = JSON.parse(frame.data) as AdminEvent;
              } catch {
                continue;
              }
              if (id !== null) {
                if (this.lastId !== null && id <= this.lastId) continue;
                this.lastId = id;
              }
              this.deliver({ kind: "event", event: { ...parsed, id } }, true);
            }
          }
        }
      }
    } catch {
      return "error";
    } finally {
      clearInterval(watchdog);
      reader.cancel().catch(() => undefined);
    }
  }

  /** Fallback while the stream is down: fetch what was missed. */
  private async poll() {
    if (this.lastId === null) return;
    try {
      const response = await fetch(`/api/core/v1/admin/events?since=${this.lastId}`, { cache: "no-store", credentials: "same-origin" });
      if (!response.ok) return;
      const body = (await response.json()) as { events: AdminEvent[]; lastId: number; resync: boolean };
      if (body.resync) {
        this.lastId = body.lastId;
        this.deliver({ kind: "resync" }, true);
        return;
      }
      for (const event of body.events) {
        if (event.id !== null && this.lastId !== null && event.id <= this.lastId) continue;
        if (event.id !== null) this.lastId = event.id;
        this.deliver({ kind: "event", event }, true);
      }
    } catch {
      // Next tick retries.
    }
  }
}

function sleep(ms: number) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}
