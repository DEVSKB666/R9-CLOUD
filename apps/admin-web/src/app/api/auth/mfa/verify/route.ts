import { NextResponse, type NextRequest } from "next/server";
import { corePost, sessionFromTokens, type CoreTokens } from "@/lib/server/core";
import { checkMutation, jsonError } from "@/lib/server/guard";
import { writeSession } from "@/lib/server/session";
import { withSession } from "@/lib/server/with-session";

export const dynamic = "force-dynamic";

/**
 * Verifying MFA rotates the session into an MFA one. The new tokens stay in the
 * sealed cookie; only the one-time recovery codes go back to the page.
 */
export async function POST(request: NextRequest) {
  const blocked = checkMutation(request);
  if (blocked) return blocked;
  const body = (await request.json().catch(() => null)) as { code?: unknown } | null;
  const code = typeof body?.code === "string" ? body.code.trim() : "";
  if (!/^[0-9]{6}$|^[A-Za-z0-9-]{8,24}$/.test(code)) return jsonError(400, "BAD_REQUEST", "Enter the 6-digit code from your authenticator app");
  return withSession(request, async (session) => {
    const { status, data } = await corePost<{ tokens?: CoreTokens; recoveryCodes?: string[]; code?: string; error?: string }>(
      "/v1/admin/mfa/verify",
      { code, refreshToken: session.refresh },
      request,
      session.access,
    );
    if (status !== 200 || !data?.tokens) {
      return NextResponse.json({ code: data?.code ?? "MFA_FAILED", error: data?.error ?? "The code did not match" }, { status: status === 200 ? 502 : status });
    }
    const response = NextResponse.json({ ok: true, recoveryCodes: data.recoveryCodes ?? [] }, { headers: { "cache-control": "no-store" } });
    writeSession(response, sessionFromTokens(data.tokens, session.createdAt));
    return response;
  });
}
