-- WenLan private storage schema v1. Stable IDs use RFC UUID byte order.
CREATE TABLE workspaces (
    ws_id BLOB PRIMARY KEY NOT NULL CHECK(length(ws_id)=16),
    head_rev INTEGER NOT NULL DEFAULT 0 CHECK(head_rev>=0),
    active_doc_id BLOB,
    FOREIGN KEY(ws_id,active_doc_id) REFERENCES documents(ws_id,doc_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE documents (
    doc_id BLOB PRIMARY KEY NOT NULL CHECK(length(doc_id)=16),
    ws_id BLOB NOT NULL REFERENCES workspaces(ws_id),
    parent_id BLOB, kind TEXT NOT NULL, order_key INTEGER NOT NULL,
    title TEXT NOT NULL, favorite INTEGER NOT NULL DEFAULT 0 CHECK(favorite IN (0,1)),
    created_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0, deleted_at INTEGER,
    doc_rev INTEGER NOT NULL DEFAULT 0 CHECK(doc_rev>=0), model_version INTEGER NOT NULL DEFAULT 1,
    UNIQUE(ws_id,doc_id),
    FOREIGN KEY(ws_id,parent_id) REFERENCES documents(ws_id,doc_id) DEFERRABLE INITIALLY DEFERRED,
    CHECK(doc_id IS NOT parent_id)
);
CREATE INDEX documents_tree ON documents(ws_id,parent_id,order_key,doc_id);
CREATE TABLE tree_state (
    ws_id BLOB NOT NULL, doc_id BLOB NOT NULL,
    PRIMARY KEY(ws_id,doc_id), FOREIGN KEY(ws_id,doc_id) REFERENCES documents(ws_id,doc_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE entities (
    entity_id BLOB PRIMARY KEY NOT NULL CHECK(length(entity_id)=16),
    doc_id BLOB NOT NULL REFERENCES documents(doc_id) ON DELETE CASCADE, kind TEXT NOT NULL,
    UNIQUE(doc_id,entity_id)
);
CREATE INDEX entity_by_doc ON entities(doc_id,kind);
CREATE TABLE doc_links (
    link_id BLOB PRIMARY KEY NOT NULL CHECK(length(link_id)=16),
    source_doc BLOB NOT NULL REFERENCES documents(doc_id), source_anchor BLOB,
    target_doc BLOB NOT NULL REFERENCES documents(doc_id), target_anchor BLOB,
    kind TEXT NOT NULL, captured_rev INTEGER, payload BLOB NOT NULL DEFAULT X'',
    FOREIGN KEY(source_doc,source_anchor) REFERENCES entities(doc_id,entity_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(target_doc,target_anchor) REFERENCES entities(doc_id,entity_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX links_by_target ON doc_links(target_doc,target_anchor);
CREATE TABLE blocks (
    block_id BLOB PRIMARY KEY NOT NULL, doc_id BLOB NOT NULL, parent_block_id BLOB,
    order_key INTEGER NOT NULL DEFAULT 0, kind TEXT NOT NULL, attrs BLOB NOT NULL DEFAULT X'',
    content_rev INTEGER NOT NULL DEFAULT 0, UNIQUE(doc_id,block_id),
    FOREIGN KEY(doc_id,block_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,parent_block_id) REFERENCES blocks(doc_id,block_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX blocks_owner ON blocks(doc_id,parent_block_id,order_key);
CREATE TABLE block_page_targets (
    block_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,ws_id BLOB NOT NULL,target_doc BLOB NOT NULL,
    FOREIGN KEY(doc_id,block_id) REFERENCES blocks(doc_id,block_id) ON DELETE CASCADE,
    FOREIGN KEY(ws_id,doc_id) REFERENCES documents(ws_id,doc_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(ws_id,target_doc) REFERENCES documents(ws_id,doc_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX child_page_inbound ON block_page_targets(target_doc);
CREATE TABLE text_chunks (
    chunk_id BLOB PRIMARY KEY NOT NULL CHECK(length(chunk_id)=32), data BLOB NOT NULL,
    byte_len INTEGER NOT NULL CHECK(length(data)=byte_len), scalar_count INTEGER NOT NULL, line_count INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE text_pieces (
    block_id BLOB NOT NULL REFERENCES blocks(block_id) ON DELETE CASCADE, piece_key INTEGER NOT NULL,
    chunk_id BLOB NOT NULL REFERENCES text_chunks(chunk_id), start_byte INTEGER NOT NULL CHECK(start_byte>=0),
    byte_len INTEGER NOT NULL CHECK(byte_len>0), PRIMARY KEY(block_id,piece_key)
) WITHOUT ROWID;
CREATE INDEX pieces_by_chunk ON text_pieces(chunk_id);
CREATE TABLE block_spans (
    block_id BLOB NOT NULL REFERENCES blocks(block_id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL, byte_len INTEGER NOT NULL CHECK(byte_len>=0), PRIMARY KEY(block_id,ordinal)
) WITHOUT ROWID;
CREATE TABLE anchors (
    anchor_id BLOB PRIMARY KEY NOT NULL, doc_id BLOB NOT NULL, block_id BLOB,
    text_position INTEGER NOT NULL CHECK(text_position>=0), affinity INTEGER NOT NULL CHECK(affinity IN (0,1)),
    FOREIGN KEY(doc_id,anchor_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,block_id) REFERENCES blocks(doc_id,block_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE doc_items (
    item_id BLOB PRIMARY KEY NOT NULL, doc_id BLOB NOT NULL, kind TEXT NOT NULL,
    start_anchor BLOB REFERENCES anchors(anchor_id), end_anchor BLOB REFERENCES anchors(anchor_id), payload BLOB NOT NULL,
    FOREIGN KEY(doc_id,item_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE workbooks (
    doc_id BLOB PRIMARY KEY NOT NULL REFERENCES documents(doc_id) ON DELETE CASCADE, active_sheet BLOB NOT NULL
);
CREATE TABLE sheets (
    sheet_id BLOB PRIMARY KEY NOT NULL, doc_id BLOB NOT NULL, name TEXT NOT NULL,
    order_key INTEGER NOT NULL DEFAULT 0, UNIQUE(doc_id,sheet_id),
    FOREIGN KEY(doc_id,sheet_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE axis_runs (
    run_id BLOB PRIMARY KEY NOT NULL, sheet_id BLOB NOT NULL REFERENCES sheets(sheet_id) ON DELETE CASCADE,
    doc_id BLOB NOT NULL, axis INTEGER NOT NULL CHECK(axis IN (0,1)),order_key INTEGER NOT NULL DEFAULT 0,
    length INTEGER NOT NULL CHECK(length BETWEEN 1 AND CASE axis WHEN 0 THEN 1048576 ELSE 16384 END),
    UNIQUE(sheet_id,axis,run_id), FOREIGN KEY(doc_id,sheet_id) REFERENCES sheets(doc_id,sheet_id),
    FOREIGN KEY(doc_id,run_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE axis_segments (
    sheet_id BLOB NOT NULL,axis INTEGER NOT NULL,order_key INTEGER NOT NULL,
    run_id BLOB NOT NULL,first_offset INTEGER NOT NULL CHECK(first_offset>=0),count INTEGER NOT NULL CHECK(count>0),
    visible INTEGER NOT NULL DEFAULT 1 CHECK(visible IN (0,1)),geometry_ref BLOB,
    PRIMARY KEY(sheet_id,axis,order_key),
    FOREIGN KEY(sheet_id,axis,run_id) REFERENCES axis_runs(sheet_id,axis,run_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX axis_inverse ON axis_segments(run_id,first_offset);
CREATE TABLE cells (
    sheet_id BLOB NOT NULL,row_run BLOB NOT NULL,row_off INTEGER NOT NULL CHECK(row_off BETWEEN 0 AND 1048575),
    col_run BLOB NOT NULL,col_off INTEGER NOT NULL CHECK(col_off BETWEEN 0 AND 16383),
    row_axis INTEGER NOT NULL DEFAULT 0 CHECK(row_axis=0), col_axis INTEGER NOT NULL DEFAULT 1 CHECK(col_axis=1),
    kind TEXT NOT NULL, payload BLOB NOT NULL, search_text TEXT NOT NULL DEFAULT '',
    PRIMARY KEY(sheet_id,row_run,row_off,col_run,col_off),
    FOREIGN KEY(sheet_id,row_axis,row_run) REFERENCES axis_runs(sheet_id,axis,run_id) ON DELETE CASCADE,
    FOREIGN KEY(sheet_id,col_axis,col_run) REFERENCES axis_runs(sheet_id,axis,run_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX cells_column ON cells(sheet_id,col_run,col_off,row_run,row_off);
CREATE TABLE sheet_ranges (
    range_id BLOB PRIMARY KEY NOT NULL REFERENCES entities(entity_id) ON DELETE CASCADE,
    sheet_id BLOB NOT NULL REFERENCES sheets(sheet_id) ON DELETE CASCADE, kind TEXT NOT NULL,
    first_row_run BLOB NOT NULL, first_row_off INTEGER NOT NULL, last_row_run BLOB NOT NULL,last_row_off INTEGER NOT NULL,
    first_col_run BLOB NOT NULL,first_col_off INTEGER NOT NULL,last_col_run BLOB NOT NULL,last_col_off INTEGER NOT NULL,
    expansion TEXT NOT NULL,payload BLOB NOT NULL
);
CREATE TABLE sheet_objects (
    object_id BLOB PRIMARY KEY NOT NULL REFERENCES entities(entity_id) ON DELETE CASCADE,
    sheet_id BLOB NOT NULL REFERENCES sheets(sheet_id) ON DELETE CASCADE,kind TEXT NOT NULL,
    payload BLOB NOT NULL,search_text TEXT NOT NULL DEFAULT ''
);
CREATE TABLE formula_defs (
    formula_id BLOB PRIMARY KEY NOT NULL REFERENCES entities(entity_id) ON DELETE CASCADE,
    sheet_id BLOB NOT NULL REFERENCES sheets(sheet_id) ON DELETE CASCADE,source TEXT NOT NULL,
    syntax_version INTEGER NOT NULL,bindings BLOB NOT NULL
);
CREATE TABLE bases (
    doc_id BLOB PRIMARY KEY NOT NULL REFERENCES documents(doc_id) ON DELETE CASCADE,
    title_field BLOB NOT NULL, active_view BLOB NOT NULL
);
CREATE TABLE base_fields (
    field_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,name TEXT NOT NULL,kind TEXT NOT NULL,
    order_key INTEGER NOT NULL DEFAULT 0, payload BLOB NOT NULL DEFAULT X'', UNIQUE(doc_id,field_id),
    FOREIGN KEY(doc_id,field_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE base_options (
    option_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,field_id BLOB NOT NULL,
    label TEXT NOT NULL,order_key INTEGER NOT NULL DEFAULT 0,
    FOREIGN KEY(doc_id,option_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,field_id) REFERENCES base_fields(doc_id,field_id) ON DELETE CASCADE
);
CREATE TABLE base_records (
    record_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,order_key INTEGER NOT NULL DEFAULT 0,
    search_text TEXT NOT NULL DEFAULT '',UNIQUE(doc_id,record_id),
    FOREIGN KEY(doc_id,record_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE record_values (
    record_id BLOB NOT NULL,field_id BLOB NOT NULL,doc_id BLOB NOT NULL, order_key INTEGER NOT NULL DEFAULT 0,
    payload BLOB NOT NULL, PRIMARY KEY(record_id,field_id),
    FOREIGN KEY(doc_id,record_id) REFERENCES base_records(doc_id,record_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,field_id) REFERENCES base_fields(doc_id,field_id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE record_links (
    record_id BLOB NOT NULL,field_id BLOB NOT NULL,target_id BLOB NOT NULL, doc_id BLOB NOT NULL,
    PRIMARY KEY(record_id,field_id,target_id),
    FOREIGN KEY(record_id,field_id) REFERENCES record_values(record_id,field_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,record_id) REFERENCES base_records(doc_id,record_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,target_id) REFERENCES base_records(doc_id,record_id) DEFERRABLE INITIALLY DEFERRED
) WITHOUT ROWID;
CREATE TABLE base_views (
    view_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,name TEXT NOT NULL,kind TEXT NOT NULL,
    order_key INTEGER NOT NULL DEFAULT 0,payload BLOB NOT NULL DEFAULT X'',
    FOREIGN KEY(doc_id,view_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE decks (
    doc_id BLOB PRIMARY KEY NOT NULL REFERENCES documents(doc_id) ON DELETE CASCADE,
    width_pt REAL NOT NULL CHECK(width_pt>0),height_pt REAL NOT NULL CHECK(height_pt>0)
);
CREATE TABLE slide_masters (
    master_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,name TEXT NOT NULL,
    order_key INTEGER NOT NULL DEFAULT 0,payload BLOB NOT NULL DEFAULT X'',UNIQUE(doc_id,master_id),
    FOREIGN KEY(doc_id,master_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE slides (
    slide_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,master_id BLOB,
    order_key INTEGER NOT NULL DEFAULT 0,notes TEXT NOT NULL DEFAULT '',search_text TEXT NOT NULL DEFAULT '',payload BLOB NOT NULL DEFAULT X'',
    UNIQUE(doc_id,slide_id), FOREIGN KEY(doc_id,slide_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,master_id) REFERENCES slide_masters(doc_id,master_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE slide_objects (
    object_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,slide_id BLOB,master_id BLOB,
    order_key INTEGER NOT NULL DEFAULT 0, payload BLOB NOT NULL DEFAULT X'',search_text TEXT NOT NULL DEFAULT '',
    CHECK((slide_id IS NULL)!=(master_id IS NULL)), UNIQUE(doc_id,object_id),
    FOREIGN KEY(doc_id,object_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,slide_id) REFERENCES slides(doc_id,slide_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,master_id) REFERENCES slide_masters(doc_id,master_id) ON DELETE CASCADE
);
CREATE TABLE slide_effects (
    effect_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,slide_id BLOB NOT NULL,target_id BLOB NOT NULL,
    order_key INTEGER NOT NULL DEFAULT 0,payload BLOB NOT NULL DEFAULT X'',
    FOREIGN KEY(doc_id,effect_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,slide_id) REFERENCES slides(doc_id,slide_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,target_id) REFERENCES slide_objects(doc_id,object_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE canvas_groups (
    group_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,parent_id BLOB,
    order_key INTEGER NOT NULL DEFAULT 0,payload BLOB NOT NULL DEFAULT X'',UNIQUE(doc_id,group_id),
    FOREIGN KEY(doc_id,group_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,parent_id) REFERENCES canvas_groups(doc_id,group_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE canvas_nodes (
    node_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,label TEXT NOT NULL DEFAULT '',lane_id BLOB,group_id BLOB,
    order_key INTEGER NOT NULL DEFAULT 0,payload BLOB NOT NULL DEFAULT X'',UNIQUE(doc_id,node_id),
    FOREIGN KEY(doc_id,node_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,lane_id) REFERENCES canvas_nodes(doc_id,node_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(doc_id,group_id) REFERENCES canvas_groups(doc_id,group_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE canvas_ports (
    port_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,node_id BLOB NOT NULL,
    order_key INTEGER NOT NULL DEFAULT 0,x REAL NOT NULL,y REAL NOT NULL,UNIQUE(node_id,port_id),
    FOREIGN KEY(doc_id,port_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,node_id) REFERENCES canvas_nodes(doc_id,node_id) ON DELETE CASCADE
);
CREATE TABLE canvas_edges (
    edge_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,from_node BLOB NOT NULL,from_port BLOB,
    to_node BLOB NOT NULL,to_port BLOB, order_key INTEGER NOT NULL DEFAULT 0,label TEXT NOT NULL DEFAULT '',payload BLOB NOT NULL DEFAULT X'',
    FOREIGN KEY(doc_id,edge_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,from_node) REFERENCES canvas_nodes(doc_id,node_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(doc_id,to_node) REFERENCES canvas_nodes(doc_id,node_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(from_node,from_port) REFERENCES canvas_ports(node_id,port_id) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY(to_node,to_port) REFERENCES canvas_ports(node_id,port_id) DEFERRABLE INITIALLY DEFERRED
);
CREATE TABLE canvas_strokes (
    stroke_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,order_key INTEGER NOT NULL DEFAULT 0,payload BLOB NOT NULL,
    FOREIGN KEY(doc_id,stroke_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE pdf_pages (
    page_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,source_sha256 BLOB,source_index INTEGER NOT NULL CHECK(source_index>=0),
    order_key INTEGER NOT NULL DEFAULT 0,rotation INTEGER NOT NULL DEFAULT 0,UNIQUE(doc_id,page_id),
    FOREIGN KEY(doc_id,page_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE
);
CREATE TABLE pdf_annotations (
    annotation_id BLOB PRIMARY KEY NOT NULL,doc_id BLOB NOT NULL,page_id BLOB NOT NULL,
    kind TEXT NOT NULL,geometry BLOB NOT NULL,search_text TEXT NOT NULL DEFAULT '',
    FOREIGN KEY(doc_id,annotation_id) REFERENCES entities(doc_id,entity_id) ON DELETE CASCADE,
    FOREIGN KEY(doc_id,page_id) REFERENCES pdf_pages(doc_id,page_id) ON DELETE CASCADE
);
CREATE TABLE operations (
    op_id BLOB PRIMARY KEY NOT NULL CHECK(length(op_id)=16),ws_id BLOB NOT NULL REFERENCES workspaces(ws_id),
    base_rev INTEGER NOT NULL, commit_rev INTEGER NOT NULL, payload_version INTEGER NOT NULL DEFAULT 1,
    payload_sha256 BLOB NOT NULL CHECK(length(payload_sha256)=32), UNIQUE(ws_id,commit_rev), CHECK(commit_rev=base_rev+1)
);
CREATE TABLE operation_parts (
    op_id BLOB NOT NULL REFERENCES operations(op_id) ON DELETE CASCADE,ordinal INTEGER NOT NULL,data BLOB NOT NULL,
    PRIMARY KEY(op_id,ordinal)
) WITHOUT ROWID;
CREATE TABLE checkpoints (
    ws_id BLOB NOT NULL REFERENCES workspaces(ws_id),ws_rev INTEGER NOT NULL,
    snapshot_path TEXT NOT NULL,sha256 BLOB NOT NULL CHECK(length(sha256)=32),PRIMARY KEY(ws_id,ws_rev)
) WITHOUT ROWID;
CREATE TABLE tombstones (
    doc_id BLOB PRIMARY KEY NOT NULL REFERENCES documents(doc_id) ON DELETE CASCADE,
    deleted_rev INTEGER NOT NULL CHECK(deleted_rev>=0)
);
CREATE INDEX blocks_page_order ON blocks(doc_id,order_key);
CREATE INDEX sheets_page_order ON sheets(doc_id,order_key);
CREATE INDEX records_page_order ON base_records(doc_id,order_key);
CREATE INDEX slides_page_order ON slides(doc_id,order_key);
CREATE INDEX nodes_page_order ON canvas_nodes(doc_id,order_key);
CREATE TRIGGER block_parent_insert AFTER INSERT ON blocks WHEN NEW.parent_block_id IS NOT NULL
BEGIN
    SELECT RAISE(ABORT,'cyclic block hierarchy') WHERE EXISTS(
        WITH RECURSIVE parents(id) AS (SELECT NEW.parent_block_id UNION SELECT b.parent_block_id FROM blocks b JOIN parents p ON b.block_id=p.id)
        SELECT 1 FROM parents WHERE id=NEW.block_id);
END;
CREATE TRIGGER block_parent_update AFTER UPDATE OF parent_block_id ON blocks WHEN NEW.parent_block_id IS NOT NULL
BEGIN
    SELECT RAISE(ABORT,'cyclic block hierarchy') WHERE EXISTS(
        WITH RECURSIVE parents(id) AS (SELECT NEW.parent_block_id UNION SELECT b.parent_block_id FROM blocks b JOIN parents p ON b.block_id=p.id)
        SELECT 1 FROM parents WHERE id=NEW.block_id);
END;
CREATE TABLE undo_watermarks (
    ws_id BLOB PRIMARY KEY NOT NULL REFERENCES workspaces(ws_id), undo_floor INTEGER NOT NULL CHECK(undo_floor>=0)
);
CREATE TABLE axis_tombstones (
    run_id BLOB NOT NULL REFERENCES axis_runs(run_id), first_offset INTEGER NOT NULL,count INTEGER NOT NULL,
    doc_id BLOB NOT NULL REFERENCES documents(doc_id),deleted_rev INTEGER NOT NULL,replacement_run BLOB NOT NULL,
    PRIMARY KEY(run_id,first_offset)
) WITHOUT ROWID;
CREATE TABLE axis_pins (
    owner_id BLOB NOT NULL,role TEXT NOT NULL,run_id BLOB NOT NULL REFERENCES axis_runs(run_id),
    first_offset INTEGER NOT NULL CHECK(first_offset>=0),count INTEGER NOT NULL CHECK(count>0),
    PRIMARY KEY(owner_id,role,run_id,first_offset)
) WITHOUT ROWID;
CREATE TABLE axis_undo_cells (
    run_id BLOB NOT NULL,first_offset INTEGER NOT NULL,row_run BLOB NOT NULL,row_off INTEGER NOT NULL,
    col_run BLOB NOT NULL,col_off INTEGER NOT NULL,kind TEXT NOT NULL,payload BLOB NOT NULL,search_text TEXT NOT NULL,
    PRIMARY KEY(run_id,first_offset,row_run,row_off,col_run,col_off),
    FOREIGN KEY(run_id,first_offset) REFERENCES axis_tombstones(run_id,first_offset) ON DELETE CASCADE
) WITHOUT ROWID;
-- These compact non-reuse markers survive reclamation of history and cell payloads.
CREATE TABLE retired_runs (run_id BLOB PRIMARY KEY NOT NULL CHECK(length(run_id)=16));
CREATE TABLE retired_axis_intervals (
    run_id BLOB NOT NULL,first_offset INTEGER NOT NULL,count INTEGER NOT NULL,PRIMARY KEY(run_id,first_offset)
) WITHOUT ROWID;
CREATE TRIGGER axis_id_never_reused BEFORE INSERT ON axis_runs WHEN EXISTS(SELECT 1 FROM retired_runs WHERE run_id=NEW.run_id)
BEGIN SELECT RAISE(ABORT,'retired axis ID'); END;
CREATE TRIGGER axis_interval_never_reused BEFORE INSERT ON axis_segments
WHEN EXISTS(SELECT 1 FROM retired_axis_intervals WHERE run_id=NEW.run_id AND NEW.first_offset<first_offset+count AND first_offset<NEW.first_offset+NEW.count)
BEGIN SELECT RAISE(ABORT,'retired axis interval'); END;
CREATE TRIGGER axis_segment_bounds BEFORE INSERT ON axis_segments
WHEN NEW.first_offset+NEW.count > (SELECT length FROM axis_runs WHERE run_id=NEW.run_id)
OR EXISTS(SELECT 1 FROM axis_segments WHERE run_id=NEW.run_id AND first_offset<NEW.first_offset+NEW.count AND NEW.first_offset<first_offset+count)
BEGIN SELECT RAISE(ABORT,'invalid or overlapping axis segment'); END;
CREATE TRIGGER axis_segment_update BEFORE UPDATE OF run_id,first_offset,count ON axis_segments
WHEN NEW.first_offset+NEW.count > (SELECT length FROM axis_runs WHERE run_id=NEW.run_id)
OR EXISTS(SELECT 1 FROM retired_axis_intervals WHERE run_id=NEW.run_id AND first_offset<NEW.first_offset+NEW.count AND NEW.first_offset<first_offset+count)
OR EXISTS(SELECT 1 FROM axis_segments WHERE run_id=NEW.run_id AND NOT(sheet_id=OLD.sheet_id AND axis=OLD.axis AND order_key=OLD.order_key) AND first_offset<NEW.first_offset+NEW.count AND NEW.first_offset<first_offset+count)
BEGIN SELECT RAISE(ABORT,'invalid or overlapping axis interval update'); END;
CREATE TRIGGER axis_run_immutable BEFORE UPDATE OF run_id,sheet_id,axis,doc_id,length ON axis_runs
BEGIN SELECT RAISE(ABORT,'axis run identity and extent are immutable'); END;
CREATE TRIGGER active_cell_coordinates BEFORE INSERT ON cells
WHEN NOT EXISTS(SELECT 1 FROM axis_segments WHERE sheet_id=NEW.sheet_id AND axis=0 AND run_id=NEW.row_run AND first_offset<=NEW.row_off AND first_offset+count>NEW.row_off)
OR NOT EXISTS(SELECT 1 FROM axis_segments WHERE sheet_id=NEW.sheet_id AND axis=1 AND run_id=NEW.col_run AND first_offset<=NEW.col_off AND first_offset+count>NEW.col_off)
BEGIN SELECT RAISE(ABORT,'inactive or out-of-range cell coordinate'); END;
CREATE TABLE retired_documents(doc_id BLOB PRIMARY KEY NOT NULL);
CREATE TRIGGER document_id_owner BEFORE INSERT ON documents
WHEN NEW.doc_id=zeroblob(16) OR EXISTS(SELECT 1 FROM workspaces WHERE ws_id=NEW.doc_id)
OR EXISTS(SELECT 1 FROM entities WHERE entity_id=NEW.doc_id) OR EXISTS(SELECT 1 FROM retired_documents WHERE doc_id=NEW.doc_id)
OR EXISTS(SELECT 1 FROM retired_runs WHERE run_id=NEW.doc_id)
BEGIN SELECT RAISE(ABORT,'document ID is reserved'); END;
CREATE TRIGGER entity_id_owner BEFORE INSERT ON entities
WHEN NEW.entity_id=zeroblob(16) OR EXISTS(SELECT 1 FROM workspaces WHERE ws_id=NEW.entity_id)
OR EXISTS(SELECT 1 FROM documents WHERE doc_id=NEW.entity_id) OR EXISTS(SELECT 1 FROM retired_documents WHERE doc_id=NEW.entity_id)
OR EXISTS(SELECT 1 FROM retired_runs WHERE run_id=NEW.entity_id)
BEGIN SELECT RAISE(ABORT,'entity ID is reserved'); END;
