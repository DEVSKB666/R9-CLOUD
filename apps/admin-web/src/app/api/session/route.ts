import { NextResponse, type NextRequest } from "next/server";
import { csrfFor, readSession, setCsrf } from "@/lib/server/session";

export const dynamic = "force-dynamic";

/** Whether a session cookie exists, plus the CSRF token for mutations. No credentials leave. */
export async function GET(request: NextRequest) {
  const session = readSession(request);
  const { token, fresh } = csrfFor(request);
  const response = NextResponse.json({ signedIn: session !== null, csrf: token }, { headers: { "cache-control": "no-store" } });
  if (fresh) setCsrf(response, token);
  return response;
}
