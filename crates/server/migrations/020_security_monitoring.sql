-- Security monitoring: events, screenshots, and suspicious processes.
-- Uses TEXT ids and BIGINT timestamps matching the rest of the schema.

CREATE TABLE IF NOT EXISTS security_events (
    id TEXT PRIMARY KEY,
    user_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    event_type TEXT NOT NULL,
    severity TEXT NOT NULL,
    details TEXT NOT NULL DEFAULT '{}',
    machine_id TEXT,
    ip_address TEXT,
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS security_events_created ON security_events(created_at);
CREATE INDEX IF NOT EXISTS security_events_user ON security_events(user_id);
CREATE INDEX IF NOT EXISTS security_events_type ON security_events(event_type);
CREATE INDEX IF NOT EXISTS security_events_severity ON security_events(severity);
CREATE INDEX IF NOT EXISTS security_events_machine ON security_events(machine_id);

CREATE TABLE IF NOT EXISTS security_screenshots (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES security_events(id) ON DELETE CASCADE,
    monitor_index INTEGER NOT NULL DEFAULT 0,
    file_size BIGINT NOT NULL DEFAULT 0,
    sha256 TEXT NOT NULL DEFAULT '',
    storage_key TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS security_screenshots_event ON security_screenshots(event_id);
CREATE INDEX IF NOT EXISTS security_screenshots_created ON security_screenshots(created_at);
