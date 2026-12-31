CREATE TABLE cases (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    number TEXT,
    examiner TEXT,
    notes TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE data_sources (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    source_path TEXT NOT NULL,
    imported_at TEXT NOT NULL DEFAULT (datetime('now')),
    source_hash_sha256 TEXT,
    hash_status TEXT DEFAULT 'unknown',
    canonical_source_path TEXT,
    evidence_size INTEGER,
    reader_kind TEXT,
    provenance_status TEXT DEFAULT 'unknown',
    provenance_warnings TEXT DEFAULT '[]',
    storage_model TEXT NOT NULL DEFAULT 'source_db',
    source_db_rel_path TEXT,
    index_rel_path TEXT,
    staging_rel_path TEXT,
    platform TEXT NOT NULL DEFAULT 'unknown',
    profile TEXT,
    import_state TEXT NOT NULL DEFAULT 'pending',
    schema_version TEXT,
    last_error TEXT
);
CREATE INDEX idx_data_sources_case_id ON data_sources(case_id);
CREATE INDEX idx_data_sources_import_state ON data_sources(import_state);

CREATE TABLE jobs (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    progress INTEGER NOT NULL DEFAULT 0,
    detail TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    started_at TEXT,
    finished_at TEXT,
    current_partition TEXT DEFAULT NULL,
    completed_partitions INTEGER DEFAULT 0,
    total_partitions INTEGER DEFAULT 0,
    partition_progress INTEGER DEFAULT 0,
    warning_count INTEGER NOT NULL DEFAULT 0,
    skipped_count INTEGER NOT NULL DEFAULT 0,
    failed_count INTEGER NOT NULL DEFAULT 0,
    partial INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_jobs_case ON jobs(case_id);
CREATE INDEX idx_jobs_status ON jobs(status);

CREATE TABLE reports (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    template_id TEXT NOT NULL,
    file_name TEXT NOT NULL,
    created_by TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'running',
    progress INTEGER,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    request_json TEXT NOT NULL DEFAULT '{}',
    error_code TEXT,
    error_message TEXT,
    file_size INTEGER,
    sha256 TEXT
);
CREATE INDEX idx_reports_case ON reports(case_id);
