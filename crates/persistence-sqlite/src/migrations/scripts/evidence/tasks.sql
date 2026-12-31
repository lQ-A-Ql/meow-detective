CREATE TABLE evidence_tasks (
    task_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK(kind IN ('carvePng','carveZip','digest','nestedImport','contentIndex','registrySearch')),
    state TEXT NOT NULL CHECK(state IN ('queued','running','cancelling','completed','failed','cancelled')),
    request_json TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    input_json TEXT NOT NULL,
    bytes_processed INTEGER NOT NULL DEFAULT 0 CHECK(bytes_processed >= 0),
    total_bytes INTEGER NOT NULL DEFAULT 0 CHECK(total_bytes >= 0),
    result_json TEXT,
    error_code TEXT,
    updated_at TEXT NOT NULL
);
CREATE UNIQUE INDEX idx_evidence_tasks_active ON evidence_tasks(case_id,fingerprint)
WHERE state IN ('queued','running','cancelling');
CREATE INDEX idx_evidence_tasks_completed ON evidence_tasks(case_id,fingerprint,state);

-- Checkpoints belong to an evidence revision, so a failed attempt can continue
-- without making its unpublished generation visible to ordinary searches.
CREATE TABLE content_index_checkpoints (
    fingerprint TEXT PRIMARY KEY,
    data_source_id TEXT NOT NULL REFERENCES data_sources(id) ON DELETE CASCADE,
    source_revision TEXT NOT NULL,
    after_id TEXT NOT NULL DEFAULT '',
    summary_json TEXT NOT NULL,
    published INTEGER NOT NULL DEFAULT 0 CHECK(published IN (0,1)),
    build_id TEXT,
    index_generation TEXT,
    directory_published INTEGER NOT NULL DEFAULT 0 CHECK(directory_published IN (0,1)),
    sealed INTEGER NOT NULL DEFAULT 0 CHECK(sealed IN (0,1)),
    index_opstamp INTEGER NOT NULL DEFAULT 0
);
