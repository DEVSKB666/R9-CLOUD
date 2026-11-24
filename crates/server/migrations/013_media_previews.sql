-- Lossless instant-preview derivatives (FLAC re-pack or original bytes) on the CDN,
-- plus waveform v4 (min/max/RMS/bands). Content-addressed: duplicates share one object.
CREATE TABLE IF NOT EXISTS media_previews(
  sample_id TEXT PRIMARY KEY,
  version TEXT NOT NULL,
  content_hash TEXT NOT NULL,
  object_key TEXT NOT NULL,
  codec TEXT NOT NULL,
  extension TEXT NOT NULL,
  bytes BIGINT NOT NULL,
  rate BIGINT NOT NULL,
  channels BIGINT NOT NULL,
  bits BIGINT NOT NULL,
  frames BIGINT NOT NULL,
  lufs DOUBLE PRECISION,
  peak DOUBLE PRECISION NOT NULL,
  created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS media_previews_content_idx ON media_previews(content_hash);
CREATE TABLE IF NOT EXISTS waveform_v4(
  content_hash TEXT PRIMARY KEY,
  data TEXT NOT NULL
);
