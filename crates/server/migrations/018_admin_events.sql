-- Admin Web realtime + monitoring. Additive only.
-- admin_events is the persistent, replayable event store behind GET /v1/admin/stream.
-- Ids come from admin_event_clock inside the writer's transaction: the row lock
-- serialises writers, so id order is commit order and readers never skip an id.
CREATE TABLE IF NOT EXISTS admin_event_clock (id BIGINT PRIMARY KEY, value BIGINT NOT NULL);
INSERT INTO admin_event_clock(id, value) VALUES (1, 0) ON CONFLICT(id) DO NOTHING;
CREATE TABLE IF NOT EXISTS admin_events (
  id BIGINT PRIMARY KEY,
  type TEXT NOT NULL,
  resource_type TEXT NOT NULL DEFAULT '',
  resource_id TEXT NOT NULL DEFAULT '',
  perm TEXT NOT NULL,
  payload TEXT NOT NULL DEFAULT '{}',
  created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS admin_events_created ON admin_events(created_at);
CREATE INDEX IF NOT EXISTS admin_events_resource ON admin_events(resource_type, resource_id);
-- One row per long-running service; written every 10 s by the service itself.
CREATE TABLE IF NOT EXISTS service_heartbeats (
  service TEXT PRIMARY KEY,
  instance TEXT NOT NULL DEFAULT '',
  git_sha TEXT NOT NULL DEFAULT '',
  started_at BIGINT NOT NULL,
  last_beat BIGINT NOT NULL,
  detail TEXT NOT NULL DEFAULT '{}'
);
-- Non-secret settings and feature flags (JSON values validated by the server).
CREATE TABLE IF NOT EXISTS app_settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_by TEXT NOT NULL,
  updated_at BIGINT NOT NULL
);
-- API request rollups, one row per minute, kept 30 days.
CREATE TABLE IF NOT EXISTS metrics_minutely (
  minute BIGINT PRIMARY KEY,
  requests BIGINT NOT NULL,
  errors BIGINT NOT NULL,
  p50_ms BIGINT NOT NULL,
  p95_ms BIGINT NOT NULL
);
