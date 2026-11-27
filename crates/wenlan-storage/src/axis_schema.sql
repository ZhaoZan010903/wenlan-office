-- Normalized ownership of complete Step 3 reference inventories. Older opaque
-- rows have no coverage record and remain conservative until rebound.
CREATE TABLE projection_coverage (
    owner_id BLOB PRIMARY KEY NOT NULL REFERENCES entities(entity_id) ON DELETE CASCADE,
    row_run BLOB,row_off INTEGER,col_run BLOB,col_off INTEGER,bound_input TEXT
);
CREATE INDEX formula_by_cell ON projection_coverage(row_run,row_off,col_run,col_off);
CREATE INDEX pins_by_interval ON axis_pins(run_id,first_offset,count);
CREATE TRIGGER projection_pins_cleanup BEFORE DELETE ON projection_coverage
BEGIN DELETE FROM axis_pins WHERE owner_id=OLD.owner_id; END;
CREATE TABLE axis_heads(
 sheet_id BLOB NOT NULL REFERENCES sheets(sheet_id) ON DELETE CASCADE,axis INTEGER NOT NULL,head INTEGER,
 PRIMARY KEY(sheet_id,axis)
) WITHOUT ROWID;
CREATE TABLE axis_history(
 entry INTEGER PRIMARY KEY, sheet_id BLOB NOT NULL REFERENCES sheets(sheet_id) ON DELETE CASCADE,
 axis INTEGER NOT NULL,parent INTEGER,digest BLOB NOT NULL,revision INTEGER NOT NULL
);
CREATE TABLE axis_redo(
 position INTEGER PRIMARY KEY, sheet_id BLOB NOT NULL REFERENCES sheets(sheet_id) ON DELETE CASCADE,
 axis INTEGER NOT NULL,entry INTEGER NOT NULL REFERENCES axis_history(entry) ON DELETE CASCADE
);
CREATE INDEX axis_redo_stack ON axis_redo(sheet_id,axis,position DESC);

-- These YanYe v0.10 rows have an explicit box and no external formula binding.
-- Accessors preserve their raw JSON. Other legacy objects stay unclassified.
CREATE VIEW legacy_axis_ranges AS
SELECT range_id owner_id, CASE kind WHEN 'merges' THEN 'typed:3' WHEN 'notes' THEN 'typed:4' ELSE 'typed:2' END role,
       first_row_run run_id,first_row_off first_offset,last_row_off-first_row_off+1 count
FROM sheet_ranges WHERE kind IN ('merges','styles','notes')
AND json_valid(CAST(payload AS TEXT))
AND first_row_run=last_row_run AND first_col_run=last_col_run
AND first_row_off<=last_row_off AND first_col_off<=last_col_off
UNION ALL
SELECT range_id, CASE kind WHEN 'merges' THEN 'typed:3' WHEN 'notes' THEN 'typed:4' ELSE 'typed:2' END,
       first_col_run,first_col_off,last_col_off-first_col_off+1
FROM sheet_ranges WHERE kind IN ('merges','styles','notes')
AND json_valid(CAST(payload AS TEXT))
AND first_row_run=last_row_run AND first_col_run=last_col_run
AND first_row_off<=last_row_off AND first_col_off<=last_col_off;
INSERT OR IGNORE INTO projection_coverage(owner_id) SELECT DISTINCT owner_id FROM legacy_axis_ranges;
INSERT OR IGNORE INTO axis_pins SELECT * FROM legacy_axis_ranges;
CREATE TRIGGER legacy_range_pins AFTER INSERT ON sheet_ranges
WHEN NEW.kind IN ('merges','styles','notes')
BEGIN
 INSERT OR IGNORE INTO projection_coverage(owner_id) SELECT owner_id FROM legacy_axis_ranges WHERE owner_id=NEW.range_id;
 INSERT OR IGNORE INTO axis_pins SELECT * FROM legacy_axis_ranges WHERE owner_id=NEW.range_id;
END;
