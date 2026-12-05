CREATE TABLE structure_request_bindings (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    client_request_key TEXT NOT NULL CHECK (
        length(trim(client_request_key)) BETWEEN 1 AND 512
    ),
    run_id TEXT NOT NULL,
    job_id TEXT NOT NULL,
    request_sha256 TEXT NOT NULL CHECK (
        length(request_sha256) = 64
        AND request_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, client_request_key),
    UNIQUE (case_id, run_id),
    FOREIGN KEY (case_id, run_id)
        REFERENCES structure_runs(case_id, run_id) ON DELETE CASCADE
);

CREATE INDEX idx_structure_request_bindings_run
ON structure_request_bindings(case_id, run_id);

CREATE TABLE structure_run_attempt_outcomes (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK (
        state IN ('succeeded','partial','failed','cancelled','interrupted')
    ),
    summary_schema TEXT NOT NULL,
    summary_json TEXT NOT NULL CHECK (
        json_valid(summary_json) AND json_type(summary_json) = 'object'
    ),
    summary_sha256 TEXT NOT NULL CHECK (
        length(summary_sha256) = 64
        AND summary_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, run_id, attempt_id),
    FOREIGN KEY (case_id, run_id, attempt_id, owner_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id, owner_id)
        ON DELETE CASCADE
);

CREATE TABLE structure_run_attempt_publications (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK (
        state IN ('succeeded','partial','failed','cancelled','interrupted')
    ),
    summary_sha256 TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('prepared','published','failed')),
    error_code TEXT,
    error_message TEXT,
    published_at TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, run_id, attempt_id),
    FOREIGN KEY (case_id, run_id, attempt_id, owner_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id, owner_id)
        ON DELETE CASCADE,
    FOREIGN KEY (case_id, run_id, attempt_id)
        REFERENCES structure_run_attempt_outcomes(case_id, run_id, attempt_id)
        ON DELETE CASCADE
);

CREATE INDEX idx_structure_publication_pending
ON structure_run_attempt_publications(case_id, status, run_id);

CREATE TABLE structure_import_manifest_handoffs (
    run_id TEXT NOT NULL,
    case_id TEXT NOT NULL,
    import_set_id TEXT NOT NULL,
    manifest_schema TEXT NOT NULL,
    manifest_payload TEXT NOT NULL,
    manifest_sha256 TEXT NOT NULL CHECK (
        length(manifest_sha256) = 64
        AND manifest_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    status TEXT NOT NULL CHECK (status IN ('prepared','written','failed')),
    error_message TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, run_id),
    FOREIGN KEY (case_id, run_id)
        REFERENCES structure_runs(case_id, run_id) ON DELETE CASCADE,
    FOREIGN KEY (import_set_id)
        REFERENCES linux_import_sets(id) ON DELETE CASCADE
);

CREATE TABLE structure_source_catalog_handoffs (
    data_source_id TEXT PRIMARY KEY,
    case_id TEXT NOT NULL,
    operation_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    handoff_json TEXT NOT NULL CHECK (
        json_valid(handoff_json) AND json_type(handoff_json) = 'object'
    ),
    handoff_sha256 TEXT NOT NULL CHECK (
        length(handoff_sha256) = 64
        AND handoff_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    status TEXT NOT NULL CHECK (status IN ('prepared','published','failed')),
    error_message TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (data_source_id)
        REFERENCES data_sources(id) ON DELETE CASCADE
);

CREATE TABLE structure_run_evidence_tasks (
    task_id TEXT NOT NULL PRIMARY KEY,
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (task_id)
        REFERENCES evidence_tasks(task_id) ON DELETE CASCADE,
    FOREIGN KEY (case_id, run_id, attempt_id, owner_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id, owner_id)
        ON DELETE CASCADE
);

CREATE INDEX idx_structure_run_evidence_tasks_run
ON structure_run_evidence_tasks(case_id, run_id, attempt_id);

CREATE TABLE structure_followup_projections (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    projection_kind TEXT NOT NULL,
    requested_version INTEGER NOT NULL CHECK (requested_version >= 0),
    completed_version INTEGER NOT NULL DEFAULT 0 CHECK (
        completed_version >= 0 AND completed_version <= requested_version
    ),
    status TEXT NOT NULL CHECK (status IN ('pending','completed','failed')),
    last_error TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, run_id, attempt_id, projection_kind),
    FOREIGN KEY (case_id, run_id, attempt_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id)
        ON DELETE CASCADE
);

ALTER TABLE source_capability ADD COLUMN result_source_revision INTEGER;
ALTER TABLE source_capability ADD COLUMN result_attempt_id TEXT;
ALTER TABLE source_capability ADD COLUMN result_owner_id TEXT;
ALTER TABLE source_capability ADD COLUMN result_receipt_id TEXT;
ALTER TABLE source_capability ADD COLUMN result_sha256 TEXT;
