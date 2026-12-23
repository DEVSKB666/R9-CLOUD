import type { NextConfig } from "next";

const production = process.env.NODE_ENV === "production";

// Preview audio streams from the preview CDN. Project covers, plugin pictures and
// project samples are short-lived signed links straight to R2.
const r2 = "https://*.r2.cloudflarestorage.com";
const mediaOrigins = (process.env.ADMIN_MEDIA_ORIGINS ?? "").split(/\s+/).filter(Boolean).join(" ");

const csp = [
  "default-src 'self'",
  // Next injects inline bootstrap scripts; no third-party script is allowed.
  `script-src 'self' 'unsafe-inline'${production ? "" : " 'unsafe-eval'"}`,
  "style-src 'self' 'unsafe-inline'",
  `img-src 'self' data: blob: ${r2} ${mediaOrigins}`.trim(),
  `media-src 'self' blob: ${r2} ${mediaOrigins}`.trim(),
  "font-src 'self'",
  // Plugin builds upload straight to R2 with a presigned URL, and project ZIPs
  // stream straight to a Google Drive resumable session (bucket/Drive CORS must
  // allow this origin).
  "connect-src 'self' https://*.r2.cloudflarestorage.com https://www.googleapis.com https://storage.googleapis.com",
  "frame-ancestors 'none'",
  "form-action 'self'",
  "base-uri 'none'",
  "object-src 'none'",
  ...(production ? ["upgrade-insecure-requests"] : []),
].join("; ");

const config: NextConfig = {
  output: "standalone",
  poweredByHeader: false,
  reactStrictMode: true,
  typedRoutes: false,
  async headers() {
    return [
      {
        source: "/:path*",
        headers: [
          { key: "Content-Security-Policy", value: csp },
          { key: "X-Content-Type-Options", value: "nosniff" },
          { key: "Referrer-Policy", value: "no-referrer" },
          { key: "X-Frame-Options", value: "DENY" },
          { key: "Permissions-Policy", value: "camera=(), microphone=(), geolocation=(), payment=()" },
          { key: "Cross-Origin-Opener-Policy", value: "same-origin" },
          ...(production ? [{ key: "Strict-Transport-Security", value: "max-age=31536000; includeSubDomains" }] : []),
        ],
      },
    ];
  },
};

export default config;
