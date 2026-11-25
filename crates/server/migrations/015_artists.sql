-- Artist pages and "inspired by" sound collections.
-- kind='official' requires the owner to have the artist's permission (approved image/bio);
-- kind='inspired' is a style collection with generated artwork and no artist imagery.
CREATE TABLE IF NOT EXISTS artists(
  slug TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL DEFAULT 'inspired',
  tagline TEXT NOT NULL DEFAULT '',
  bio TEXT NOT NULL DEFAULT '',
  genres TEXT NOT NULL DEFAULT '[]',
  palette TEXT NOT NULL DEFAULT '[]',
  hero_image TEXT NOT NULL DEFAULT '',
  links TEXT NOT NULL DEFAULT '[]',
  pack_ids TEXT NOT NULL DEFAULT '[]',
  signature_ids TEXT NOT NULL DEFAULT '[]',
  published BIGINT NOT NULL DEFAULT 0,
  sort_order BIGINT NOT NULL DEFAULT 0,
  updated_at BIGINT NOT NULL
);
