ALTER TABLE content_index_checkpoints ADD COLUMN build_id TEXT;
ALTER TABLE content_index_checkpoints ADD COLUMN index_generation TEXT;
ALTER TABLE content_index_checkpoints ADD COLUMN directory_published INTEGER NOT NULL DEFAULT 0 CHECK(directory_published IN (0,1));
ALTER TABLE content_index_checkpoints ADD COLUMN sealed INTEGER NOT NULL DEFAULT 0 CHECK(sealed IN (0,1));
ALTER TABLE content_index_checkpoints ADD COLUMN index_opstamp INTEGER NOT NULL DEFAULT 0;
ALTER TABLE structure_request_bindings ADD COLUMN input_sha256 TEXT;
ALTER TABLE structure_request_bindings ADD COLUMN desktop_sha256 TEXT;

UPDATE content_index_checkpoints
SET directory_published=published;

CREATE TABLE mcp_task_dispatch (
    task_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    request_json TEXT NOT NULL CHECK(json_valid(request_json)),
    started INTEGER NOT NULL DEFAULT 0 CHECK(started IN (0,1))
);

CREATE TABLE case_projection_source_receipts (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES data_sources(id) ON DELETE CASCADE,
    generation TEXT NOT NULL,
    PRIMARY KEY(case_id,source_id)
);
