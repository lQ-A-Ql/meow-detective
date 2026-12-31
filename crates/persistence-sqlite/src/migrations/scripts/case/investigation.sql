CREATE TABLE investigation_steps (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL,
    step_kind TEXT NOT NULL,
    params_json TEXT NOT NULL DEFAULT '{}',
    timestamp TEXT NOT NULL,
    duration_ms INTEGER,
    case_state_hash TEXT,
    success INTEGER,
    error_code TEXT,
    FOREIGN KEY (case_id) REFERENCES cases(id) ON DELETE CASCADE
);

CREATE INDEX idx_investigation_steps_case ON investigation_steps(case_id);
CREATE INDEX idx_investigation_steps_kind ON investigation_steps(step_kind);
CREATE INDEX idx_investigation_steps_timestamp ON investigation_steps(timestamp);
CREATE INDEX idx_steps_case_page ON investigation_steps(case_id, timestamp DESC, id DESC);
