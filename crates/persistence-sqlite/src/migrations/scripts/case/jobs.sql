CREATE TABLE batch_jobs (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    plan_json TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL DEFAULT 'queued',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    started_at TEXT,
    completed_at TEXT,
    FOREIGN KEY (case_id) REFERENCES cases(id) ON DELETE CASCADE
);

CREATE INDEX idx_batch_jobs_case ON batch_jobs(case_id);
CREATE INDEX idx_batch_jobs_status ON batch_jobs(status);
