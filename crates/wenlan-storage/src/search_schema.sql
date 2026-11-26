CREATE TABLE index_queue (
    kind TEXT NOT NULL, entity_id BLOB NOT NULL, doc_id BLOB NOT NULL,
    requested_rev INTEGER NOT NULL, PRIMARY KEY(kind,entity_id)
) WITHOUT ROWID;
CREATE INDEX pending_by_document ON index_queue(doc_id);
CREATE TABLE search_units (
    rowid INTEGER PRIMARY KEY, doc_id BLOB NOT NULL, kind TEXT NOT NULL,
    entity_id BLOB NOT NULL, part INTEGER NOT NULL, revision INTEGER NOT NULL,
    folded TEXT NOT NULL, UNIQUE(kind,entity_id,part)
);
CREATE VIRTUAL TABLE search_fts USING fts5(
    folded, content='search_units',content_rowid='rowid',tokenize='trigram'
);
CREATE TRIGGER search_unit_add AFTER INSERT ON search_units BEGIN
    INSERT INTO search_fts(rowid,folded) VALUES(new.rowid,new.folded);
END;
CREATE TRIGGER search_unit_remove AFTER DELETE ON search_units BEGIN
    INSERT INTO search_fts(search_fts,rowid,folded) VALUES('delete',old.rowid,old.folded);
END;
CREATE TABLE search_short (
    term TEXT NOT NULL,kind TEXT NOT NULL,entity_id BLOB NOT NULL,doc_id BLOB NOT NULL,
    PRIMARY KEY(term,kind,entity_id)
) WITHOUT ROWID;
CREATE INDEX short_by_entity ON search_short(kind,entity_id);
CREATE TRIGGER index_document_revision AFTER UPDATE OF doc_rev ON documents BEGIN
    UPDATE index_queue SET requested_rev=new.doc_rev WHERE doc_id=new.doc_id;
END;
CREATE TRIGGER index_document_purge AFTER DELETE ON documents BEGIN
    DELETE FROM index_queue WHERE doc_id=old.doc_id;
    DELETE FROM search_units WHERE doc_id=old.doc_id;
    DELETE FROM search_short WHERE doc_id=old.doc_id;
END;
