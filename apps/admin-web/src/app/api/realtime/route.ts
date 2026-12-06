import { NextResponse, type NextRequest } from "next/server";
import { clientHeaders, coreUrl } from "@/lib/server/core";
import { jsonError } from "@/lib/server/guard";
import { withSession } from "@/lib/server/with-session";

export const dynamic = "force-dynamic";

/**
 * SSE pass-through to /v1/admin/stream. The Core ends the stream when the access
 * token expires (event `reauth`); the client reconnects here with its last id
 * and this handler refreshes the session on the way.
 */
export async function GET(request: NextRequest) {
  const last = request.headers.get("last-event-id") ?? request.nextUrl.searchParams.get("lastEventId");
  if (last !== null && !/^[0-9]{1,18}$/.test(last)) return jsonError(400, "BAD_REQUEST", "Invalid event id");
  return withSession(request, async (session) => {
    const controller = new AbortController();
    request.signal.addEventListener("abort", () => controller.abort());
    let upstream: Response;
    try {
      upstream = await fetch(coreUrl("/v1/admin/stream"), {
        headers: {
          ...clientHeaders(request),
          authorization: `Bearer ${session.access}`,
          accept: "text/event-stream",
          ...(last ? { "last-event-id": last } : {}),
        },
        cache: "no-store",
        signal: controller.signal,
      });
    } catch {
      return jsonError(502, "CORE_UNAVAILABLE", "Realtime is unavailable");
    }
    if (!upstream.ok || !upstream.body) {
      const text = await upstream.text().catch(() => "");
      return new NextResponse(text || null, { status: upstream.status, headers: { "content-type": "application/json", "cache-control": "no-store" } });
    }
    return new NextResponse(upstream.body, {
      status: 200,
      headers: {
        "content-type": "text/event-stream; charset=utf-8",
        "cache-control": "no-store, no-transform",
        "x-accel-buffering": "no",
        connection: "keep-alive",
      },
    });
  });
}
