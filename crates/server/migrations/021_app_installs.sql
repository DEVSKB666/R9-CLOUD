-- Which app versions are in use: one row per installation, keyed by a random
-- id the app makes for itself (no account, no IP). Additive only.
CREATE TABLE IF NOT EXISTS app_installs (
  install_id TEXT PRIMARY KEY,
  version TEXT NOT NULL,
  target TEXT NOT NULL,
  arch TEXT NOT NULL,
  channel TEXT NOT NULL,
  last_seen BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS app_installs_seen ON app_installs(last_seen);
