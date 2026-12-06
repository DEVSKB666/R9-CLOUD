import { createHash, randomBytes } from "node:crypto";
import { NextResponse, type NextRequest } from "next/server";
import { corePost } from "@/lib/server/core";
import { env } from "@/lib/server/env";
import { writeFlow } from "@/lib/server/session";
import { safeNext } from "@/lib/safe-next";

export const dynamic = "force-dynamic";

/** Start Google sign-in through the Core API with PKCE held in a sealed cookie. */
export async function GET(request: NextRequest) {
  const { publicUrl, callbackUrl } = env();
  const verifier = randomBytes(32).toString("base64url");
  const challenge = createHash("sha256").update(verifier).digest("base64url");
  const next = safeNext(request.nextUrl.searchParams.get("next"));
  try {
    const { status, data } = await corePost<{ url?: string }>("/v1/auth/google/start", { redirect_uri: callbackUrl, challenge }, request);
    const url = data?.url;
    if (status !== 200 || !url || !url.startsWith("https://accounts.google.com/")) {
      return NextResponse.redirect(new URL(`/login?error=${status === 429 ? "busy" : "unavailable"}`, publicUrl), 303);
    }
    const response = NextResponse.redirect(url, 303);
    writeFlow(response, { verifier, next, createdAt: Date.now() });
    response.headers.set("cache-control", "no-store");
    return response;
  } catch {
    return NextResponse.redirect(new URL("/login?error=unavailable", publicUrl), 303);
  }
}
