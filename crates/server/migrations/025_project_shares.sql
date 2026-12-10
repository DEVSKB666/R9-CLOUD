-- Public, read-only share links for Project Library projects (Phase 4).
-- A token is an unguessable handle; the public endpoint reads through the
-- server's own connection, so row-level security still shields the table from
-- the anon/authenticated roles.
CREATE TABLE IF NOT EXISTS project_shares(
  token TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  created_by TEXT NOT NULL DEFAULT '',
  created_at BIGINT NOT NULL DEFAULT 0,
  revoked BIGINT NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS project_shares_project ON project_shares(project_id);
