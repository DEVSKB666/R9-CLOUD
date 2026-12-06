import { NextResponse, type NextRequest } from "next/server";
import { corePost, sessionFromTokens, type CoreTokens } from "@/lib/server/core";
import { env } from "@/lib/server/env";
import { cookieNames, ensureCsrf, readFlow, writeSession } from "@/lib/server/session";

export const dynamic = "force-dynamic";

function toLogin(reason: string) {
  const response = NextResponse.redirect(new URL(`/login?error=${reason}`, env().publicUrl), 303);
  response.cookies.set(cookieNames().flow, "", { path: "/", maxAge: 0, secure: env().secureCookies, httpOnly: true, sameSite: "lax" });
  return response;
}

/** The Core API returns here with a one-time ticket; exchange it with our PKCE verifier. */
export async function GET(request: NextRequest) {
  const params = request.nextUrl.searchParams;
  const error = params.get("error");
  if (error) return toLogin(error === "not_staff" ? "not_staff" : "denied");
  const code = params.get("code");
  const flow = readFlow(request);
  if (!code || code.length > 200 || !flow) return toLogin("expired");
  try {
    const { status, data } = await corePost<CoreTokens>("/v1/auth/session/exchange", { code, verifier: flow.verifier }, request);
    if (status === 403) return toLogin("not_staff");
    if (status !== 200 || !data?.access_token) return toLogin("expired");
    // A Strict cookie set during a cross-site redirect chain is not sent on the
    // next hop, so finish with a same-site navigation from this page.
    const target = flow.next.replace(/[&<>"']/g, "");
    const html = `<!doctype html><meta charset="utf-8"><meta http-equiv="refresh" content="0;url=${target}"><title>R9-CLOUD Admin</title><p style="font-family:sans-serif">กำลังเข้าสู่ระบบ…</p>`;
    const response = new NextResponse(html, { status: 200, headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" } });
    writeSession(response, sessionFromTokens(data, Date.now()));
    ensureCsrf(request, response);
    response.cookies.set(cookieNames().flow, "", { path: "/", maxAge: 0, secure: env().secureCookies, httpOnly: true, sameSite: "lax" });
    return response;
  } catch {
    return toLogin("unavailable");
  }
}
