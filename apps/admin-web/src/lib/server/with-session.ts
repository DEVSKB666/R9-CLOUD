import "server-only";
import type { NextRequest, NextResponse } from "next/server";
import { freshSession } from "./core";
import { jsonError } from "./guard";
import { clearSession, readSession, writeSession, type Session } from "./session";

/**
 * Run a handler with a valid, refreshed session. A rotated session is written
 * back on the response; an expired one clears the cookies.
 */
export async function withSession(request: NextRequest, handler: (session: Session) => Promise<NextResponse>): Promise<NextResponse> {
  const stored = readSession(request);
  if (!stored) {
    const response = jsonError(401, "UNAUTHENTICATED", "Your session has ended. Sign in again.");
    clearSession(response);
    return response;
  }
  const { session, rotated } = await freshSession(stored, request);
  if (!session) {
    const response = jsonError(401, "UNAUTHENTICATED", "Your session has ended. Sign in again.");
    clearSession(response);
    return response;
  }
  const response = await handler(session);
  if (rotated) writeSession(response, session);
  return response;
}
