CREATE TABLE IF NOT EXISTS download_logs (
  id BIGSERIAL PRIMARY KEY,
  user_id TEXT NOT NULL,
  user_email TEXT NOT NULL DEFAULT '',
  track_title TEXT NOT NULL DEFAULT '',
  artist TEXT NOT NULL DEFAULT '',
  service TEXT NOT NULL DEFAULT '',
  quality TEXT NOT NULL DEFAULT '',
  source_url TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL DEFAULT 'started',
  error_message TEXT NOT NULL DEFAULT '',
  file_format TEXT NOT NULL DEFAULT '',
  file_size_bytes BIGINT NOT NULL DEFAULT 0,
  duration_ms BIGINT NOT NULL DEFAULT 0,
  created_at BIGINT NOT NULL DEFAULT 0,
  completed_at BIGINT NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS download_logs_user ON download_logs(user_id);
CREATE INDEX IF NOT EXISTS download_logs_created ON download_logs(created_at DESC);
