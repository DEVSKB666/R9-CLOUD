import { NextResponse, type NextRequest } from "next/server";
import { clientHeaders, coreUrl } from "@/lib/server/core";
import { allowedCorePath, checkMutation, jsonError } from "@/lib/server/guard";
import { withSession } from "@/lib/server/with-session";

export const dynamic = "force-dynamic";

const MAX_BODY = 1_000_000;
const MAX_COVER_BODY = 14 * 1024 * 1024;
const PASS_RESPONSE = ["content-type", "content-disposition", "cache-control", "retry-after"];

/** Allowlisted pass-through to the Core API. The bearer token is added here and never leaves the server. */
async function forward(request: NextRequest, context: { params: Promise<{ path: string[] }> }) {
  const { path } = await context.params;
  const joined = path.map((segment) => encodeURIComponent(decodeURIComponent(segment))).join("/");
  if (!allowedCorePath(joined)) return jsonError(404, "NOT_FOUND", "Not found");
  const blocked = checkMutation(request);
  if (blocked) return blocked;
  let body: ArrayBuffer | undefined;
  if (!["GET", "HEAD"].includes(request.method)) {
    body = await request.arrayBuffer();
    // Cover uploads carry an image as base64 (the Core accepts up to 10 MB decoded).
    const limit = joined === "v1/admin/covers" ? MAX_COVER_BODY : MAX_BODY;
    if (body.byteLength > limit) return jsonError(413, "TOO_LARGE", "Request is too large");
  }
  return withSession(request, async (session) => {
    const headers: Record<string, string> = { ...clientHeaders(request), authorization: `Bearer ${session.access}` };
    for (const name of ["content-type", "accept", "idempotency-key"]) {
      const value = request.headers.get(name);
      if (value) headers[name] = value.slice(0, 200);
    }
    let upstream: Response;
    try {
      upstream = await fetch(`${coreUrl(joined)}${request.nextUrl.search}`, {
        method: request.method,
        headers,
        body: body && body.byteLength > 0 ? body : undefined,
        cache: "no-store",
        redirect: "manual",
        signal: AbortSignal.timeout(60_000),
      });
    } catch {
      return jsonError(502, "CORE_UNAVAILABLE", "The Core API did not respond");
    }
    const out = new Headers({ "cache-control": "no-store" });
    for (const name of PASS_RESPONSE) {
      const value = upstream.headers.get(name);
      if (value) out.set(name, value);
    }
    return new NextResponse(upstream.status === 204 ? null : upstream.body, { status: upstream.status, headers: out });
  });
}

export { forward as GET, forward as POST, forward as PUT, forward as PATCH, forward as DELETE };
