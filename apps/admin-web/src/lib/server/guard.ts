import "server-only";
import { NextResponse, type NextRequest } from "next/server";
import { env } from "./env";
import { cookieNames } from "./session";

export function jsonError(status: number, code: string, error: string) {
  return NextResponse.json({ code, error }, { status, headers: { "cache-control": "no-store" } });
}

/**
 * Mutations must come from this origin and carry the double-submit token.
 * SameSite=Strict on the session cookie is the first line; this is the second.
 */
export function checkMutation(request: NextRequest): NextResponse | null {
  if (["GET", "HEAD", "OPTIONS"].includes(request.method)) return null;
  const origin = request.headers.get("origin");
  if (origin !== env().publicUrl) return jsonError(403, "CSRF", "Request origin is not allowed");
  const site = request.headers.get("sec-fetch-site");
  if (site && site !== "same-origin") return jsonError(403, "CSRF", "Cross-site request blocked");
  const cookie = request.cookies.get(cookieNames().csrf)?.value;
  const header = request.headers.get("x-csrf-token");
  if (!cookie || !header || cookie.length !== header.length || !timingSafeEqual(cookie, header)) {
    return jsonError(403, "CSRF", "Missing or invalid CSRF token. Reload the page.");
  }
  return null;
}

function timingSafeEqual(a: string, b: string) {
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

/**
 * Core paths the browser may reach through the BFF. Everything else is refused,
 * including token-issuing auth endpoints (handled by /api/auth/*).
 */
export function allowedCorePath(path: string): boolean {
  if (!/^v1\/[A-Za-z0-9._~\-/:%]+$/.test(path) || path.includes("..") || path.includes("//")) return false;
  if (path === "v1/admin/mfa/verify" || path === "v1/admin/stream") return false;
  if (path.startsWith("v1/admin/")) return true;
  return ["v1/categories", "v1/previews/lookup"].includes(path) || /^v1\/waveforms\/[A-Za-z0-9-]{1,64}\/v4$/.test(path) || /^v1\/covers\/[A-Za-z0-9-]{1,64}\/image$/.test(path);
}
