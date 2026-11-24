CREATE TABLE IF NOT EXISTS presets(id TEXT PRIMARY KEY,pack_id TEXT NOT NULL REFERENCES packs(id),name TEXT NOT NULL,filename TEXT NOT NULL,tags TEXT NOT NULL DEFAULT '[]',inspection TEXT NOT NULL DEFAULT '{}',bytes BIGINT NOT NULL DEFAULT 0,sha256 TEXT NOT NULL DEFAULT '',version TEXT NOT NULL,status TEXT NOT NULL DEFAULT 'published',created_at BIGINT NOT NULL);
CREATE INDEX IF NOT EXISTS presets_pack ON presets(pack_id);
CREATE INDEX IF NOT EXISTS presets_status ON presets(status);
CREATE TABLE IF NOT EXISTS preset_sources(preset_id TEXT PRIMARY KEY REFERENCES presets(id),root_id TEXT NOT NULL,file_id TEXT NOT NULL,payload TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS preset_sources_file ON preset_sources(root_id,file_id);
