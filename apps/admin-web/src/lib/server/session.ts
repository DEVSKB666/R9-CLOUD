import "server-only";
import { randomBytes } from "node:crypto";
import type { NextRequest, NextResponse } from "next/server";
import { env } from "./env";
import { seal, unseal } from "./seal";

/** What the browser holds, sealed. Tokens never reach client JavaScript. */
export interface Session {
  /** Core access token (5 minutes). */
  access: string;
  /** Core refresh token (rotates on use). */
  refresh: string;
  /** Access expiry, ms since epoch. */
  accessExpiresAt: number;
  /** When the user signed in; the Core caps the session at 12 hours. */
  createdAt: number;
}

export interface LoginFlow {
  verifier: string;
  next: string;
  createdAt: number;
}

export const SESSION_MAX_AGE = 12 * 60 * 60;
const FLOW_MAX_AGE = 5 * 60;

export function cookieNames() {
  const secure = env().secureCookies;
  return {
    session: secure ? "__Host-r9a_session" : "r9a_session",
    flow: secure ? "__Host-r9a_flow" : "r9a_flow",
    // Readable by the page: the double-submit CSRF value, not a credential.
    csrf: secure ? "__Host-r9a_csrf" : "r9a_csrf",
  };
}

export function readSession(request: NextRequest): Session | null {
  const session = unseal<Session>(env().sessionSecret, request.cookies.get(cookieNames().session)?.value, "session");
  if (!session || Date.now() - session.createdAt > SESSION_MAX_AGE * 1000) return null;
  return session;
}

export function writeSession(response: NextResponse, session: Session) {
  const { secureCookies, sessionSecret } = env();
  const names = cookieNames();
  const remaining = Math.max(1, Math.floor((session.createdAt + SESSION_MAX_AGE * 1000 - Date.now()) / 1000));
  response.cookies.set(names.session, seal(sessionSecret, session, "session"), {
    httpOnly: true,
    secure: secureCookies,
    sameSite: "strict",
    path: "/",
    maxAge: remaining,
  });
}

export function csrfFor(request: NextRequest): { token: string; fresh: boolean } {
  const existing = request.cookies.get(cookieNames().csrf)?.value;
  if (existing && /^[A-Za-z0-9_-]{32,64}$/.test(existing)) return { token: existing, fresh: false };
  return { token: randomBytes(24).toString("base64url"), fresh: true };
}

export function setCsrf(response: NextResponse, token: string) {
  response.cookies.set(cookieNames().csrf, token, { httpOnly: false, secure: env().secureCookies, sameSite: "strict", path: "/", maxAge: SESSION_MAX_AGE });
}

export function ensureCsrf(request: NextRequest, response: NextResponse): string {
  const { token, fresh } = csrfFor(request);
  if (fresh) setCsrf(response, token);
  return token;
}

export function clearSession(response: NextResponse) {
  const names = cookieNames();
  for (const name of [names.session, names.csrf, names.flow]) {
    response.cookies.set(name, "", { httpOnly: name !== names.csrf, secure: env().secureCookies, sameSite: "strict", path: "/", maxAge: 0 });
  }
}

export function writeFlow(response: NextResponse, flow: LoginFlow) {
  // Lax: the cookie must survive the top-level return from Google via the Core API.
  response.cookies.set(cookieNames().flow, seal(env().sessionSecret, flow, "flow"), {
    httpOnly: true,
    secure: env().secureCookies,
    sameSite: "lax",
    path: "/",
    maxAge: FLOW_MAX_AGE,
  });
}

export function readFlow(request: NextRequest): LoginFlow | null {
  const flow = unseal<LoginFlow>(env().sessionSecret, request.cookies.get(cookieNames().flow)?.value, "flow");
  if (!flow || Date.now() - flow.createdAt > FLOW_MAX_AGE * 1000) return null;
  return flow;
}
