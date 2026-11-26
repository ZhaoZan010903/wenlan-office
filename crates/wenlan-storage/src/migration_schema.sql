-- Lossless source fields and provenance accompany the projections used by the native editors.
CREATE TABLE IF NOT EXISTS text_file_formats(doc_id BLOB PRIMARY KEY REFERENCES documents(doc_id),encoding TEXT NOT NULL,bom INTEGER NOT NULL,preferred_eol TEXT NOT NULL,line_map TEXT);
CREATE TABLE IF NOT EXISTS legacy_unlocated_files(doc_id BLOB PRIMARY KEY REFERENCES documents(doc_id),file_id BLOB NOT NULL,disk_json TEXT NOT NULL,base_sha256 BLOB,dirty INTEGER NOT NULL,close_acknowledged INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS migrated_assets(asset_id BLOB PRIMARY KEY,doc_id BLOB NOT NULL REFERENCES documents(doc_id),media_type TEXT NOT NULL,sha256 BLOB NOT NULL REFERENCES blobs(sha256));
CREATE TABLE IF NOT EXISTS migration_runs (
    source_sha256 TEXT PRIMARY KEY, adapter_version INTEGER NOT NULL, sqlite_version INTEGER NOT NULL,
    business_schema INTEGER NOT NULL, source_revision INTEGER NOT NULL,
    workspace_id BLOB NOT NULL REFERENCES workspaces(ws_id), source_meta TEXT NOT NULL, library_json TEXT
);
CREATE TABLE IF NOT EXISTS legacy_id_map (
    source_sha256 TEXT NOT NULL REFERENCES migration_runs(source_sha256),
    kind TEXT NOT NULL, scope TEXT NOT NULL, legacy_key TEXT NOT NULL,
    entity_id BLOB NOT NULL CHECK(length(entity_id)=16), PRIMARY KEY(source_sha256,kind,scope,legacy_key),
    UNIQUE(source_sha256,entity_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS legacy_archive_files (
    source_sha256 TEXT NOT NULL REFERENCES migration_runs(source_sha256),
    relative_path TEXT NOT NULL, asset_id BLOB NOT NULL CHECK(length(asset_id)=16),
    role TEXT NOT NULL CHECK(role='migration-source'), sha256 BLOB NOT NULL,
    PRIMARY KEY(source_sha256,relative_path),
    FOREIGN KEY(asset_id,role,sha256) REFERENCES blob_refs(owner_id,role,sha256)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS legacy_pages (
    doc_id BLOB PRIMARY KEY REFERENCES documents(doc_id),
    source_kind TEXT NOT NULL, resolved_json TEXT NOT NULL, content_sha256 BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS legacy_commits (
    source_sha256 TEXT NOT NULL REFERENCES migration_runs(source_sha256), revision INTEGER NOT NULL,
    operation_id TEXT NOT NULL, digest TEXT NOT NULL, PRIMARY KEY(source_sha256, revision),
    UNIQUE(source_sha256, operation_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS legacy_package_status (
    doc_id BLOB PRIMARY KEY REFERENCES documents(doc_id), file_id BLOB NOT NULL,
    base_sha256 BLOB NOT NULL CHECK(length(base_sha256)=32), available INTEGER NOT NULL CHECK(available IN(0,1))
) WITHOUT ROWID;
