CREATE TABLE IF NOT EXISTS canonical_packs(id TEXT PRIMARY KEY,title TEXT NOT NULL,folder_id TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS canonical_pack_files(file_id TEXT PRIMARY KEY,pack_id TEXT NOT NULL,path TEXT NOT NULL,state TEXT NOT NULL DEFAULT 'pending',error TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS canonical_pack_path ON canonical_pack_files(pack_id,path);
CREATE TABLE IF NOT EXISTS canonical_pack_aliases(alias_id TEXT PRIMARY KEY,target_id TEXT NOT NULL);
