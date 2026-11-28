CREATE INDEX IF NOT EXISTS file_receipts_by_revision ON write_receipts(file_id,sha256,output_rev);
CREATE TABLE IF NOT EXISTS file_backup_times (
    file_id BLOB NOT NULL REFERENCES files(file_id),
    sha256 BLOB NOT NULL REFERENCES blobs(sha256),
    captured_at INTEGER NOT NULL,
    PRIMARY KEY(file_id,sha256)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS file_backup_versions (
    seq INTEGER PRIMARY KEY,
    file_id BLOB NOT NULL REFERENCES files(file_id),
    sha256 BLOB NOT NULL REFERENCES blobs(sha256),
    UNIQUE (file_id, sha256)
);
CREATE TRIGGER IF NOT EXISTS capture_original_insert AFTER INSERT ON file_backups
WHEN COALESCE((SELECT value FROM file_settings WHERE key='keep_backup_history'),'1')='1'
BEGIN
    INSERT INTO file_backup_versions(file_id,sha256) SELECT NEW.file_id, NEW.sha256
      WHERE NOT EXISTS (SELECT 1 FROM file_backup_versions WHERE file_id=NEW.file_id AND sha256=NEW.sha256);
END;
CREATE TRIGGER IF NOT EXISTS capture_original_update AFTER UPDATE OF sha256 ON file_backups
WHEN COALESCE((SELECT value FROM file_settings WHERE key='keep_backup_history'),'1')='1'
BEGIN
    INSERT INTO file_backup_versions(file_id,sha256) SELECT OLD.file_id, OLD.sha256
      WHERE NOT EXISTS (SELECT 1 FROM file_backup_versions WHERE file_id=OLD.file_id AND sha256=OLD.sha256);
    INSERT INTO file_backup_versions(file_id,sha256) SELECT NEW.file_id, NEW.sha256
      WHERE NOT EXISTS (SELECT 1 FROM file_backup_versions WHERE file_id=NEW.file_id AND sha256=NEW.sha256);
END;
