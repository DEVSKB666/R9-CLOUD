# R9-CLOUD Admin Web: Next.js standalone server, non-root, no secrets baked in.
# Build: docker build -t r9-cloud-admin --build-arg ADMIN_MEDIA_ORIGINS="https://cdn.example" apps/admin-web
FROM node:22-bookworm-slim AS deps
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --no-audit --no-fund

FROM node:22-bookworm-slim AS build
WORKDIR /app
ENV NEXT_TELEMETRY_DISABLED=1
# The Content-Security-Policy is computed at build time; list the preview CDN origin(s) here.
ARG ADMIN_MEDIA_ORIGINS=""
ENV ADMIN_MEDIA_ORIGINS=${ADMIN_MEDIA_ORIGINS}
COPY --from=deps /app/node_modules ./node_modules
COPY . .
RUN npm run build

FROM node:22-bookworm-slim AS runtime
WORKDIR /app
ENV NODE_ENV=production \
    NEXT_TELEMETRY_DISABLED=1 \
    PORT=3000 \
    HOSTNAME=0.0.0.0
ARG R9_GIT_SHA=dev
ENV R9_GIT_SHA=${R9_GIT_SHA}
COPY --from=build --chown=node:node /app/.next/standalone ./
COPY --from=build --chown=node:node /app/.next/static ./.next/static
COPY --from=build --chown=node:node /app/public ./public
USER node
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD ["node", "-e", "fetch('http://127.0.0.1:3000/api/health').then(r=>process.exit(r.ok?0:1)).catch(()=>process.exit(1))"]
# Node handles SIGTERM directly (no shell wrapper), so `docker stop` drains cleanly.
CMD ["node", "server.js"]
