CREATE TABLE IF NOT EXISTS asset_registry(id TEXT PRIMARY KEY,asset_kind TEXT NOT NULL,logical_key TEXT NOT NULL,pack_id TEXT NOT NULL DEFAULT '',root_id TEXT NOT NULL DEFAULT '',file_id TEXT NOT NULL DEFAULT '',version TEXT NOT NULL DEFAULT '',created_at BIGINT NOT NULL);
CREATE INDEX IF NOT EXISTS asset_logical ON asset_registry(logical_key);
CREATE INDEX IF NOT EXISTS asset_pack ON asset_registry(pack_id);
CREATE TABLE IF NOT EXISTS asset_metadata_base(asset_id TEXT PRIMARY KEY,payload TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS metadata_overrides(logical_key TEXT NOT NULL,field TEXT NOT NULL,value TEXT NOT NULL,updated_by TEXT NOT NULL,updated_at BIGINT NOT NULL,PRIMARY KEY(logical_key,field));
CREATE TABLE IF NOT EXISTS categories(id TEXT PRIMARY KEY,parent_id TEXT REFERENCES categories(id),name TEXT NOT NULL,created_at BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS cover_assets(id TEXT PRIMARY KEY,small_key TEXT NOT NULL,large_key TEXT NOT NULL,small_sha256 TEXT NOT NULL,large_sha256 TEXT NOT NULL,created_at BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS cover_candidates(id TEXT PRIMARY KEY,root_id TEXT NOT NULL,file_id TEXT NOT NULL,folder_id TEXT NOT NULL,name TEXT NOT NULL,version TEXT NOT NULL,payload TEXT NOT NULL,cover_asset_id TEXT NOT NULL DEFAULT '',state TEXT NOT NULL DEFAULT 'pending');
CREATE INDEX IF NOT EXISTS covers_folder ON cover_candidates(root_id,folder_id);

CREATE TABLE IF NOT EXISTS asset_cover_links(asset_id TEXT PRIMARY KEY,cover_asset_id TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS cover_links_cover ON asset_cover_links(cover_asset_id);
CREATE TABLE IF NOT EXISTS asset_metadata_effective(asset_id TEXT PRIMARY KEY,payload TEXT NOT NULL);
