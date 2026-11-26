CREATE TABLE IF NOT EXISTS index_queue (
    kind TEXT NOT NULL, entity_id BLOB NOT NULL, doc_id BLOB NOT NULL,
    requested_rev INTEGER NOT NULL, PRIMARY KEY(kind,entity_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS pending_by_document ON index_queue(doc_id);
CREATE TABLE IF NOT EXISTS search_units (
    rowid INTEGER PRIMARY KEY, doc_id BLOB NOT NULL, kind TEXT NOT NULL,
    entity_id BLOB NOT NULL, part INTEGER NOT NULL, revision INTEGER NOT NULL,
    folded TEXT NOT NULL, UNIQUE(kind,entity_id,part)
);
CREATE VIRTUAL TABLE IF NOT EXISTS search_fts USING fts5(
    folded, content='search_units',content_rowid='rowid',tokenize='trigram'
);
CREATE TRIGGER IF NOT EXISTS search_unit_add AFTER INSERT ON search_units BEGIN
    INSERT INTO search_fts(rowid,folded) VALUES(new.rowid,new.folded);
END;
CREATE TRIGGER IF NOT EXISTS search_unit_remove AFTER DELETE ON search_units BEGIN
    INSERT INTO search_fts(search_fts,rowid,folded) VALUES('delete',old.rowid,old.folded);
END;
CREATE TABLE IF NOT EXISTS search_short (
    term TEXT NOT NULL,kind TEXT NOT NULL,entity_id BLOB NOT NULL,doc_id BLOB NOT NULL,
    PRIMARY KEY(term,kind,entity_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS short_by_entity ON search_short(kind,entity_id);
-- Large blocks are scanned only for one- and two-scalar queries. Both foreign keys
-- clean up the marker even when a whole document is removed before the worker wakes.
CREATE TABLE IF NOT EXISTS search_short_scan (
    block_id BLOB PRIMARY KEY REFERENCES blocks(block_id) ON DELETE CASCADE,
    doc_id BLOB NOT NULL REFERENCES documents(doc_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS short_scan_by_document ON search_short_scan(doc_id);
CREATE TRIGGER IF NOT EXISTS index_document_revision AFTER UPDATE OF doc_rev ON documents BEGIN
    UPDATE index_queue SET requested_rev=new.doc_rev WHERE doc_id=new.doc_id;
END;
CREATE TRIGGER IF NOT EXISTS index_document_purge AFTER DELETE ON documents BEGIN
    DELETE FROM index_queue WHERE doc_id=old.doc_id;
    DELETE FROM search_units WHERE doc_id=old.doc_id;
    DELETE FROM search_short WHERE doc_id=old.doc_id;
END;
