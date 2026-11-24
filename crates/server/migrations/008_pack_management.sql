CREATE TABLE IF NOT EXISTS pack_lifecycle(pack_id TEXT PRIMARY KEY,state TEXT NOT NULL DEFAULT 'published',updated_at BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS pack_source_exclusions(pack_id TEXT NOT NULL,root_id TEXT NOT NULL,file_id TEXT NOT NULL,PRIMARY KEY(pack_id,root_id,file_id));
CREATE INDEX IF NOT EXISTS pack_exclusion_file ON pack_source_exclusions(root_id,file_id);
