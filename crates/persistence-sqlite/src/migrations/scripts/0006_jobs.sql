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
    partition_progress INTEGER DEFAULT 0
);

CREATE INDEX idx_jobs_case ON jobs(case_id);
CREATE INDEX idx_jobs_status ON jobs(status);
