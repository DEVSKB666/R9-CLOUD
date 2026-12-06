import { NextResponse } from "next/server";

export const dynamic = "force-dynamic";

/** Liveness for Docker and r9-deploy. Reports this process only; the Core is checked in Monitoring. */
export function GET() {
  return NextResponse.json(
    { status: "ok", service: "admin-web", version: process.env.R9_GIT_SHA ?? "dev", uptimeSeconds: Math.round(process.uptime()) },
    { headers: { "cache-control": "no-store" } },
  );
}
