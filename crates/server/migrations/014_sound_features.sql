-- Audio fingerprint per sample: tempo/key/kind, character tags and an
-- L2-normalised embedding (base64 little-endian f32) for "find similar".
CREATE TABLE IF NOT EXISTS sound_features(
  sample_id TEXT PRIMARY KEY,
  version TEXT NOT NULL,
  bpm DOUBLE PRECISION,
  audio_key TEXT,
  kind TEXT NOT NULL,
  character TEXT NOT NULL DEFAULT '[]',
  embedding TEXT NOT NULL,
  created_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS sound_features_kind_idx ON sound_features(kind);
