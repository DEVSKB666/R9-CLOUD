CREATE TABLE IF NOT EXISTS catalog_extras(
    id TEXT PRIMARY KEY, root_id TEXT NOT NULL, file_id TEXT NOT NULL, version TEXT NOT NULL,
    entry_path TEXT NOT NULL DEFAULT '', pack_id TEXT NOT NULL REFERENCES packs(id),
    kind TEXT NOT NULL, plugin TEXT NOT NULL DEFAULT '', plugin_override TEXT NOT NULL DEFAULT '',
    filename TEXT NOT NULL, folder_path TEXT NOT NULL, search_text TEXT NOT NULL,
    byte_size BIGINT NOT NULL, manifest TEXT NOT NULL, preview TEXT,
    preview_state TEXT NOT NULL DEFAULT 'pending', attempts BIGINT NOT NULL DEFAULT 0,
    next_attempt BIGINT NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'published',
    created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS catalog_extras_scope ON catalog_extras(kind,status,pack_id,plugin,created_at,id);
CREATE INDEX IF NOT EXISTS catalog_extras_order ON catalog_extras(kind,status,created_at,id);
CREATE INDEX IF NOT EXISTS catalog_extras_source ON catalog_extras(root_id,file_id,version);
CREATE INDEX IF NOT EXISTS catalog_extras_preview ON catalog_extras(preview_state,next_attempt,id);
CREATE INDEX IF NOT EXISTS samples_catalog_cursor ON samples(status,created_at,id);
CREATE INDEX IF NOT EXISTS presets_catalog_cursor ON presets(status,created_at,id);
CREATE TABLE IF NOT EXISTS drive_feed(
    id TEXT PRIMARY KEY, cursor TEXT NOT NULL, sequence BIGINT NOT NULL DEFAULT 0,
    last_checked BIGINT NOT NULL DEFAULT 0, retry_after BIGINT NOT NULL DEFAULT 0,
    failures BIGINT NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS drive_feed_pages(
    feed TEXT NOT NULL, sequence BIGINT NOT NULL, payload TEXT NOT NULL,
    PRIMARY KEY(feed,sequence)
);
CREATE TABLE IF NOT EXISTS drive_watch_channels(
    id TEXT PRIMARY KEY, secret_hash TEXT NOT NULL, resource_id TEXT NOT NULL DEFAULT '',
    expiration BIGINT NOT NULL, wake_at BIGINT NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS waveform_peak_cache(
    content_key TEXT PRIMARY KEY, peaks TEXT NOT NULL,
    duration DOUBLE PRECISION NOT NULL, coverage DOUBLE PRECISION NOT NULL,
    rate BIGINT NOT NULL, channels BIGINT NOT NULL
);
CREATE TABLE IF NOT EXISTS sample_waveforms(
    sample_id TEXT PRIMARY KEY REFERENCES samples(id) ON DELETE CASCADE,
    content_key TEXT NOT NULL REFERENCES waveform_peak_cache(content_key)
);
CREATE INDEX IF NOT EXISTS waveform_jobs_pending ON source_jobs(next_attempt,id)
    WHERE kind='waveform-envelope' AND state IN ('queued','retry');
CREATE TABLE IF NOT EXISTS waveform_details(
    content_key TEXT PRIMARY KEY REFERENCES waveform_peak_cache(content_key) ON DELETE CASCADE,
    frames BIGINT NOT NULL, bins BIGINT NOT NULL, lanes BIGINT NOT NULL,
    overview TEXT NOT NULL, detail TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS waveform_v3_jobs_pending ON source_jobs(next_attempt,id)
    WHERE kind='waveform-v3' AND state IN ('queued','retry');
CREATE TABLE IF NOT EXISTS pilot_audio_cache(
    object_key TEXT PRIMARY KEY, tier TEXT NOT NULL, bytes BIGINT NOT NULL,
    accessed_at BIGINT NOT NULL, ready BIGINT NOT NULL, etag TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS pilot_audio_cache_lru ON pilot_audio_cache(tier,accessed_at);
