CREATE TABLE IF NOT EXISTS media_derivatives(asset_id TEXT PRIMARY KEY,version TEXT NOT NULL,object_key TEXT NOT NULL DEFAULT '',sha256 TEXT NOT NULL DEFAULT '',state TEXT NOT NULL DEFAULT 'pending',error TEXT NOT NULL DEFAULT '',updated_at BIGINT NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS source_job_leases(job_id TEXT PRIMARY KEY,owner TEXT NOT NULL,expires_at BIGINT NOT NULL);
CREATE TABLE IF NOT EXISTS pack_cover_candidates(pack_id TEXT NOT NULL,image_url TEXT NOT NULL,title TEXT NOT NULL,source_url TEXT NOT NULL,PRIMARY KEY(pack_id,image_url));
