-- Admin Web: staff roles, TOTP enrolment and sign-in events. Additive only.
-- The Owner is still OWNER_USER_ID; admin_members never holds the 'owner' role.
CREATE TABLE IF NOT EXISTS admin_members (
  user_id TEXT PRIMARY KEY REFERENCES users(id),
  role TEXT NOT NULL CHECK (role IN ('administrator','content_manager','support','viewer')),
  created_by TEXT NOT NULL,
  created_at BIGINT NOT NULL,
  updated_at BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS admin_mfa (
  user_id TEXT PRIMARY KEY REFERENCES users(id),
  secret_enc TEXT NOT NULL,
  enabled_at BIGINT,
  last_step BIGINT NOT NULL DEFAULT 0,
  recovery_hashes TEXT NOT NULL DEFAULT '[]',
  created_at BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS auth_events (
  id TEXT PRIMARY KEY,
  user_id TEXT,
  kind TEXT NOT NULL,
  ok BIGINT NOT NULL,
  client_kind TEXT NOT NULL DEFAULT '',
  ip_hash TEXT NOT NULL DEFAULT '',
  user_agent TEXT NOT NULL DEFAULT '',
  detail TEXT NOT NULL DEFAULT '',
  created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS auth_events_created ON auth_events(created_at);
CREATE INDEX IF NOT EXISTS auth_events_user ON auth_events(user_id, created_at);
CREATE INDEX IF NOT EXISTS audit_log_created ON audit_log(created_at);
CREATE INDEX IF NOT EXISTS audit_log_actor ON audit_log(actor_id, created_at);
-- Columns added by the server when absent (SQLite has no ADD COLUMN IF NOT EXISTS):
--   login_flows.client_kind TEXT NOT NULL DEFAULT 'desktop'
--   login_tickets.client_kind TEXT NOT NULL DEFAULT 'desktop'
--   login_sessions.id TEXT, client_kind TEXT, user_agent TEXT, ip_hash TEXT,
--   login_sessions.created_at BIGINT, last_seen_at BIGINT, mfa_at BIGINT
-- See docs/admin/ADMIN_DEPLOYMENT.md for the PostgreSQL statements.
