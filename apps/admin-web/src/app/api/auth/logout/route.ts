import { NextResponse, type NextRequest } from "next/server";
import { corePost } from "@/lib/server/core";
import { checkMutation } from "@/lib/server/guard";
import { clearSession, readSession } from "@/lib/server/session";

export const dynamic = "force-dynamic";

/** Revoke the Core session, then drop the cookies. */
export async function POST(request: NextRequest) {
  const blocked = checkMutation(request);
  if (blocked) return blocked;
  const session = readSession(request);
  if (session) {
    await corePost("/v1/auth/session/revoke", { refresh_token: session.refresh }, request).catch(() => null);
  }
  const response = NextResponse.json({ ok: true }, { headers: { "cache-control": "no-store" } });
  clearSession(response);
  return response;
}
