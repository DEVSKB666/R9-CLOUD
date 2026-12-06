-- Admin Web modules: analytics, notifications, backups, plugin catalog. Additive only.
-- Usage is counted from the day this ships; nothing is backfilled or estimated.
CREATE TABLE IF NOT EXISTS usage_events (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  sample_id TEXT NOT NULL DEFAULT '',
  pack_id TEXT NOT NULL DEFAULT '',
  platform TEXT NOT NULL DEFAULT '',
  country TEXT NOT NULL DEFAULT '',
  created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS usage_events_created ON usage_events(created_at);
CREATE INDEX IF NOT EXISTS usage_events_kind ON usage_events(kind, created_at);
CREATE INDEX IF NOT EXISTS usage_events_user ON usage_events(user_id, created_at);
CREATE INDEX IF NOT EXISTS usage_events_sample ON usage_events(sample_id, created_at);

CREATE TABLE IF NOT EXISTS admin_notifications (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  severity TEXT NOT NULL CHECK (severity IN ('info','warning','critical')),
  title TEXT NOT NULL,
  body TEXT NOT NULL DEFAULT '',
  resource_type TEXT NOT NULL DEFAULT '',
  resource_id TEXT NOT NULL DEFAULT '',
  perm TEXT NOT NULL DEFAULT 'admin.read',
  dedupe_key TEXT NOT NULL DEFAULT '',
  created_by TEXT NOT NULL DEFAULT 'system',
  created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS admin_notifications_created ON admin_notifications(created_at);
CREATE INDEX IF NOT EXISTS admin_notifications_dedupe ON admin_notifications(dedupe_key, created_at);
CREATE TABLE IF NOT EXISTS admin_notification_reads (
  user_id TEXT NOT NULL,
  notification_id TEXT NOT NULL,
  read_at BIGINT NOT NULL,
  PRIMARY KEY (user_id, notification_id)
);

-- Written by deploy/backup-production.sh after each restic run.
CREATE TABLE IF NOT EXISTS backup_runs (
  id TEXT PRIMARY KEY,
  started_at BIGINT NOT NULL,
  finished_at BIGINT NOT NULL,
  ok BIGINT NOT NULL,
  size_bytes BIGINT NOT NULL DEFAULT 0,
  snapshot_id TEXT NOT NULL DEFAULT '',
  error TEXT NOT NULL DEFAULT '',
  host TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS backup_runs_started ON backup_runs(started_at);

-- Plugin catalog only. There is no plugin host runtime; see ADMIN_MIGRATION_PLAN (DEFER).
CREATE TABLE IF NOT EXISTS plugins (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  vendor TEXT NOT NULL DEFAULT '',
  description TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','published','archived')),
  created_at BIGINT NOT NULL,
  updated_at BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS plugin_versions (
  id TEXT PRIMARY KEY,
  plugin_id TEXT NOT NULL REFERENCES plugins(id),
  version TEXT NOT NULL,
  format TEXT NOT NULL CHECK (format IN ('vst2','vst3','au','clap')),
  os TEXT NOT NULL CHECK (os IN ('windows','macos')),
  arch TEXT NOT NULL CHECK (arch IN ('x64','arm64','universal')),
  object_key TEXT NOT NULL DEFAULT '',
  bytes BIGINT NOT NULL DEFAULT 0,
  sha256 TEXT NOT NULL DEFAULT '',
  compat_status TEXT NOT NULL DEFAULT 'untested' CHECK (compat_status IN ('untested','compatible','issues','incompatible')),
  notes TEXT NOT NULL DEFAULT '',
  created_at BIGINT NOT NULL,
  UNIQUE (plugin_id, version, format, os, arch)
);
