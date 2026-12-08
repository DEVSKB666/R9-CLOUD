-- Catalog sync sends only the newest event of each sound (older ones are
-- superseded: an event carries the sound's current state). This index finds
-- "is there a newer event for this sound" without a table scan. Additive only.
CREATE INDEX IF NOT EXISTS catalog_events_sample_latest ON catalog_events(sample_id, id);
