CREATE TABLE IF NOT EXISTS file_settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS files(
    file_id BLOB PRIMARY KEY CHECK(length(file_id)=16), path TEXT NOT NULL,
    path_key TEXT NOT NULL UNIQUE, observed_sha BLOB CHECK(length(observed_sha)=32),
    observed_identity BLOB, recent INTEGER NOT NULL, trashed INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS bindings(
    file_id BLOB NOT NULL REFERENCES files(file_id), doc_id BLOB NOT NULL CHECK(length(doc_id)=16),
    base_sha256 BLOB CHECK(length(base_sha256)=32), saved_doc_rev INTEGER NOT NULL,
    current_doc_rev INTEGER NOT NULL, dirty INTEGER NOT NULL, close_acknowledged INTEGER NOT NULL,
    extension TEXT NOT NULL, format_options BLOB, PRIMARY KEY(file_id, doc_id),
    FOREIGN KEY(doc_id) REFERENCES documents(doc_id) DEFERRABLE INITIALLY DEFERRED,
    CHECK(current_doc_rev>=saved_doc_rev AND saved_doc_rev>=0)
);
CREATE TABLE IF NOT EXISTS file_backups(
    file_id BLOB PRIMARY KEY REFERENCES files(file_id), sha256 BLOB NOT NULL CHECK(length(sha256)=32)
);
CREATE TABLE IF NOT EXISTS blobs(sha256 BLOB PRIMARY KEY CHECK(length(sha256)=32), byte_len INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS blob_refs(owner_id BLOB NOT NULL, role TEXT NOT NULL,
    sha256 BLOB NOT NULL REFERENCES blobs(sha256), PRIMARY KEY(owner_id,role,sha256));
CREATE TABLE IF NOT EXISTS package_bases(file_id BLOB NOT NULL REFERENCES files(file_id),
    base_sha256 BLOB NOT NULL REFERENCES blobs(sha256), PRIMARY KEY(file_id,base_sha256));
CREATE TABLE IF NOT EXISTS binding_bases(
    file_id BLOB NOT NULL, doc_id BLOB NOT NULL, doc_rev INTEGER NOT NULL CHECK(doc_rev>=0), base_sha256 BLOB NOT NULL,
    PRIMARY KEY(file_id,doc_id,doc_rev), FOREIGN KEY(file_id,doc_id) REFERENCES bindings(file_id,doc_id),
    FOREIGN KEY(file_id,base_sha256) REFERENCES package_bases(file_id,base_sha256));
CREATE TABLE IF NOT EXISTS write_intents(
    intent_id TEXT PRIMARY KEY, file_id BLOB NOT NULL CHECK(length(file_id)=16),
    path TEXT NOT NULL, path_key TEXT NOT NULL UNIQUE, before_sha BLOB, before_identity BLOB,
    after_sha BLOB NOT NULL CHECK(length(after_sha)=32), doc_id BLOB, output_rev INTEGER NOT NULL,
    stage_identity BLOB NOT NULL, phase TEXT NOT NULL CHECK(phase IN('prepared','backed','conflict')),
    FOREIGN KEY(doc_id) REFERENCES documents(doc_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE IF NOT EXISTS write_receipts(intent_id TEXT PRIMARY KEY,file_id BLOB NOT NULL,
    sha256 BLOB NOT NULL CHECK(length(sha256)=32), output_rev INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS file_cleanup(intent_id TEXT NOT NULL REFERENCES write_receipts(intent_id),
    target TEXT NOT NULL, suffix TEXT NOT NULL CHECK(suffix IN ('part','displaced')),
    expected_sha BLOB NOT NULL CHECK(length(expected_sha)=32), expected_identity BLOB NOT NULL,
    PRIMARY KEY(intent_id,suffix));
-- Directory relocations serialize independently of content encoding and hashing.
CREATE TABLE IF NOT EXISTS file_location_intent(
    slot INTEGER PRIMARY KEY CHECK(slot=1), source TEXT NOT NULL, target TEXT, identity BLOB NOT NULL
);
