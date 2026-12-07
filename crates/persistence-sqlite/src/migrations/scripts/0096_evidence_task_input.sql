ALTER TABLE evidence_tasks RENAME COLUMN source_revision TO input_json;
ALTER TABLE nested_range_sources ADD COLUMN parent_file_ref_json TEXT;
