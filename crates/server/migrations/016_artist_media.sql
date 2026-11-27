-- Artist media: owner-uploaded photos (CDN URLs), reference sounds that define the
-- style (used to rank matching packs), and owner research notes with sources.
-- Applied automatically by the server; run by hand where EXISTING_SCHEMA=1.
ALTER TABLE artists ADD COLUMN IF NOT EXISTS images TEXT NOT NULL DEFAULT '[]';
ALTER TABLE artists ADD COLUMN IF NOT EXISTS reference_ids TEXT NOT NULL DEFAULT '[]';
ALTER TABLE artists ADD COLUMN IF NOT EXISTS research TEXT NOT NULL DEFAULT '';
