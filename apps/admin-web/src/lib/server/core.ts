import "server-only";
import type { NextRequest } from "next/server";
import { env } from "./env";
import type { Session } from "./session";

export interface CoreTokens {
  access_token: string;
  refresh_token: string;
  expires_in: number;
}

/** Headers the Core API uses for rate limiting, audit and analytics. */
export function clientHeaders(request: NextRequest): Record<string, string> {
  const headers: Record<string, string> = {};
  for (const name of ["cf-connecting-ip", "cf-ipcountry", "user-agent"]) {
    const value = request.headers.get(name);
    if (value) headers[name] = value.slice(0, 512);
  }
  return headers;
}

export function coreUrl(path: string): string {
  return `${env().coreUrl}${path.startsWith("/") ? path : `/${path}`}`;
}

export async function corePost<T>(path: string, body: unknown, request: NextRequest, bearer?: string): Promise<{ status: number; data: T | null }> {
  const response = await fetch(coreUrl(path), {
    method: "POST",
    headers: {
      "content-type": "application/json",
      ...clientHeaders(request),
      ...(bearer ? { authorization: `Bearer ${bearer}` } : {}),
    },
    body: JSON.stringify(body),
    cache: "no-store",
    signal: AbortSignal.timeout(15_000),
  });
  const data = response.status === 204 ? null : ((await response.json().catch(() => null)) as T | null);
  return { status: response.status, data };
}

export function sessionFromTokens(tokens: CoreTokens, createdAt: number): Session {
  return {
    access: tokens.access_token,
    refresh: tokens.refresh_token,
    accessExpiresAt: Date.now() + tokens.expires_in * 1000,
    createdAt,
  };
}

/**
 * Refresh tokens rotate, so concurrent requests carrying the same old refresh
 * token must share one refresh. Results are kept briefly for late arrivals.
 */
const inflight = new Map<string, { at: number; promise: Promise<Session | null> }>();

export async function freshSession(session: Session, request: NextRequest): Promise<{ session: Session | null; rotated: boolean }> {
  if (session.accessExpiresAt - Date.now() > 30_000) return { session, rotated: false };
  const now = Date.now();
  for (const [key, entry] of inflight) if (now - entry.at > 60_000) inflight.delete(key);
  let entry = inflight.get(session.refresh);
  if (!entry) {
    const promise = corePost<CoreTokens>("/v1/auth/session/refresh", { refresh_token: session.refresh }, request)
      .then(({ status, data }) => (status === 200 && data ? sessionFromTokens(data, session.createdAt) : null))
      .catch(() => null);
    entry = { at: now, promise };
    inflight.set(session.refresh, entry);
  }
  const next = await entry.promise;
  return { session: next, rotated: next !== null };
}
