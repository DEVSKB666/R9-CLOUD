CREATE INDEX IF NOT EXISTS source_assets_root_file ON source_assets(root_id,file_id);
CREATE INDEX IF NOT EXISTS drive_archive_entries_file ON drive_archive_entries(drive_file_id);
CREATE INDEX IF NOT EXISTS drive_extract_folders_file ON drive_extract_folders(drive_id);
