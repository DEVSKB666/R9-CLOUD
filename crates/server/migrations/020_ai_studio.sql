-- AI studio: weekly collections the AI drafts and the team publishes, and a
-- record of scheduled runs (daily digest, weekly collection). Additive only.
CREATE TABLE IF NOT EXISTS featured_collections (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  sample_ids TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','published','archived')),
  source TEXT NOT NULL DEFAULT 'ai',
  model TEXT NOT NULL DEFAULT '',
  created_by TEXT NOT NULL,
  created_at BIGINT NOT NULL,
  published_at BIGINT
);
CREATE INDEX IF NOT EXISTS featured_collections_status ON featured_collections(status, created_at);

CREATE TABLE IF NOT EXISTS scheduled_runs (
  run_key TEXT PRIMARY KEY,
  done_at BIGINT NOT NULL
);
