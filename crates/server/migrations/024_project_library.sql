-- Project Library (Phase 1): a staff-managed catalog of FL Studio projects.
-- Staff upload a project ZIP; a background worker extracts it, derives previews
-- and waveforms for each sample, and classifies samples/presets/plugins.
-- TEXT ids and BIGINT timestamps, matching the rest of the schema. Additive
-- only (CREATE TABLE/INDEX IF NOT EXISTS), safe on SQLite and PostgreSQL.

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    owner_user_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    slug TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT '',
    cover_object_key TEXT,
    source_object_key TEXT NOT NULL DEFAULT '',
    source_sha256 TEXT NOT NULL DEFAULT '',
    daw TEXT NOT NULL DEFAULT 'fl-studio',
    daw_version TEXT NOT NULL DEFAULT '',
    bpm DOUBLE PRECISION,
    audio_key TEXT,
    byte_size BIGINT NOT NULL DEFAULT 0,
    asset_count BIGINT NOT NULL DEFAULT 0,
    sample_count BIGINT NOT NULL DEFAULT 0,
    plugin_count BIGINT NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'uploading',
    favorite BIGINT NOT NULL DEFAULT 0,
    error TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS projects_status ON projects(status, created_at, id);
CREATE INDEX IF NOT EXISTS projects_owner ON projects(owner_user_id, created_at);
CREATE INDEX IF NOT EXISTS projects_category ON projects(category, created_at);
CREATE INDEX IF NOT EXISTS projects_favorite ON projects(favorite, created_at);

-- One row per file pulled out of the project ZIP (samples, presets, the .flp,
-- MIDI, and anything else kept). Audio samples also get a preview + waveform.
CREATE TABLE IF NOT EXISTS project_assets (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    entry_path TEXT NOT NULL,
    filename TEXT NOT NULL,
    folder_path TEXT NOT NULL DEFAULT '',
    byte_size BIGINT NOT NULL DEFAULT 0,
    content_sha256 TEXT NOT NULL DEFAULT '',
    plugin_key TEXT NOT NULL DEFAULT '',
    instrument TEXT NOT NULL DEFAULT '',
    sound_types TEXT NOT NULL DEFAULT '[]',
    genres TEXT NOT NULL DEFAULT '[]',
    duration DOUBLE PRECISION,
    preview_object_key TEXT,
    preview_state TEXT NOT NULL DEFAULT 'pending',
    created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS project_assets_project ON project_assets(project_id, kind, filename);
CREATE INDEX IF NOT EXISTS project_assets_kind ON project_assets(kind, created_at);

-- Links a project sample to the shared content-addressed waveform cache
-- (waveform_peak_cache / waveform_details), mirroring sample_waveforms.
CREATE TABLE IF NOT EXISTS project_sample_waveforms (
    project_asset_id TEXT PRIMARY KEY REFERENCES project_assets(id) ON DELETE CASCADE,
    content_key TEXT NOT NULL
);

-- Plugins a project depends on, aggregated from its preset files (Phase 1) and
-- later from the .flp channel rack (Phase 2).
CREATE TABLE IF NOT EXISTS project_plugins (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    plugin_key TEXT NOT NULL,
    display_name TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL DEFAULT 'preset',
    asset_count BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (project_id, plugin_key)
);
CREATE INDEX IF NOT EXISTS project_plugins_plugin ON project_plugins(plugin_key);

-- Cache of plugin icon images, keyed by a normalized plugin key. Fetched once
-- from an allowlisted external source and stored in object storage; shared
-- across every project that references the plugin.
CREATE TABLE IF NOT EXISTS plugin_icons (
    plugin_key TEXT PRIMARY KEY,
    display_name TEXT NOT NULL DEFAULT '',
    object_key TEXT,
    source_url TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL DEFAULT 'pending',
    attempts BIGINT NOT NULL DEFAULT 0,
    next_attempt BIGINT NOT NULL DEFAULT 0,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS plugin_icons_pending ON plugin_icons(state, next_attempt);
