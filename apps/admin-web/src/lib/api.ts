"use client";

import type { z } from "zod";

export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
  get forbidden() {
    return this.status === 403;
  }
  get notFound() {
    return this.status === 404;
  }
}

let csrf: Promise<string> | null = null;

export function csrfToken(): Promise<string> {
  csrf ??= fetch("/api/session", { cache: "no-store", credentials: "same-origin" })
    .then((r) => r.json() as Promise<{ csrf: string }>)
    .then((v) => v.csrf)
    .catch((error: unknown) => {
      csrf = null;
      throw error;
    });
  return csrf;
}

function signIn() {
  const next = window.location.pathname + window.location.search;
  window.location.assign(`/login?expired=1&next=${encodeURIComponent(next)}`);
}

export interface RequestOptions<T> {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  schema?: z.ZodType<T>;
  idempotencyKey?: string;
  signal?: AbortSignal;
}

/** Call the Core API through the BFF. `path` is a Core path such as `v1/admin/jobs?state=failed`. */
export async function api<T = unknown>(path: string, options: RequestOptions<T> = {}): Promise<T> {
  const method = options.method ?? "GET";
  const headers: Record<string, string> = { accept: "application/json" };
  if (method !== "GET") headers["x-csrf-token"] = await csrfToken();
  if (options.body !== undefined) headers["content-type"] = "application/json";
  if (options.idempotencyKey) headers["idempotency-key"] = options.idempotencyKey;
  const response = await fetch(`/api/core/${path.replace(/^\/+/, "")}`, {
    method,
    headers,
    body: options.body === undefined ? undefined : JSON.stringify(options.body),
    credentials: "same-origin",
    cache: "no-store",
    signal: options.signal,
  });
  if (response.status === 401) {
    signIn();
    throw new ApiError(401, "UNAUTHENTICATED", "Your session has ended");
  }
  const text = await response.text();
  const data: unknown = text ? safeJson(text) : null;
  if (!response.ok) {
    const body = (data ?? {}) as { code?: string; error?: string };
    throw new ApiError(response.status, body.code ?? `HTTP_${response.status}`, body.error ?? `Request failed (${response.status})`);
  }
  if (options.schema) {
    const parsed = options.schema.safeParse(data);
    if (!parsed.success) {
      console.error("Unexpected Core response", path, parsed.error.issues.slice(0, 3));
      throw new ApiError(502, "BAD_RESPONSE", "The server returned data this page does not understand");
    }
    return parsed.data;
  }
  return data as T;
}

function safeJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

/** Download a CSV export through the BFF. */
export async function download(path: string, filename: string) {
  const response = await fetch(`/api/core/${path}`, { credentials: "same-origin", cache: "no-store" });
  if (response.status === 401) return signIn();
  if (!response.ok) throw new ApiError(response.status, "EXPORT_FAILED", "Export failed");
  const url = URL.createObjectURL(await response.blob());
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export async function signOut() {
  await fetch("/api/auth/logout", { method: "POST", headers: { "x-csrf-token": await csrfToken() }, credentials: "same-origin" }).catch(() => null);
  window.location.assign("/login?signedOut=1");
}

export function newIdempotencyKey(): string {
  return crypto.randomUUID();
}
