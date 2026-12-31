CREATE TABLE structure_run_capabilities (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    capability_id TEXT NOT NULL,
    work_key TEXT NOT NULL,
    checkpoint_id TEXT NOT NULL,
    event_sequence INTEGER NOT NULL CHECK(event_sequence > 0),
    scope_id TEXT NOT NULL,
    view_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    capability_json TEXT NOT NULL CHECK(json_valid(capability_json)),
    PRIMARY KEY(case_id, run_id, attempt_id, capability_id),
    FOREIGN KEY(case_id, run_id, attempt_id, work_key, checkpoint_id)
        REFERENCES structure_run_activity_checkpoints
            (case_id, run_id, attempt_id, work_key, checkpoint_id) ON DELETE CASCADE
);

CREATE INDEX idx_structure_run_capabilities_view
    ON structure_run_capabilities(case_id, run_id, attempt_id, view_id, kind, capability_id);

CREATE TABLE structure_run_binding_progress (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    operation_id TEXT NOT NULL,
    anchor_id TEXT NOT NULL,
    next_position INTEGER NOT NULL CHECK(next_position >= 0),
    complete INTEGER NOT NULL CHECK(complete IN (0,1)),
    PRIMARY KEY(case_id, run_id, attempt_id, adapter_id, operation_id, anchor_id),
    FOREIGN KEY(case_id, run_id, attempt_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id) ON DELETE CASCADE
);
