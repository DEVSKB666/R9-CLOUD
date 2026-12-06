import "server-only";

export interface ServerEnv {
  /** Core API on the private compose network, e.g. http://api:8787. */
  coreUrl: string;
  /** Public origin of this app, e.g. https://admin.r9clubradio.com. */
  publicUrl: string;
  /** Exact callback registered with the Core API (ADMIN_WEB_CALLBACK_URL there). */
  callbackUrl: string;
  /** Secret for the encrypted session cookie (32+ characters). */
  sessionSecret: string;
  secureCookies: boolean;
}

let cached: ServerEnv | undefined;

function required(name: string): string {
  const value = process.env[name]?.trim();
  if (!value) throw new Error(`${name} is not set`);
  return value;
}

export function env(): ServerEnv {
  if (cached) return cached;
  const coreUrl = required("CORE_API_INTERNAL_URL").replace(/\/+$/, "");
  const publicUrl = required("ADMIN_PUBLIC_URL").replace(/\/+$/, "");
  const sessionSecret = required("ADMIN_SESSION_SECRET");
  if (sessionSecret.length < 32) throw new Error("ADMIN_SESSION_SECRET must be at least 32 characters");
  const origin = new URL(publicUrl);
  const local = origin.hostname === "localhost" || origin.hostname === "127.0.0.1";
  if (origin.protocol !== "https:" && !local) throw new Error("ADMIN_PUBLIC_URL must use https");
  cached = {
    coreUrl,
    publicUrl: origin.origin,
    callbackUrl: `${origin.origin}/api/auth/callback`,
    sessionSecret,
    secureCookies: origin.protocol === "https:",
  };
  return cached;
}
