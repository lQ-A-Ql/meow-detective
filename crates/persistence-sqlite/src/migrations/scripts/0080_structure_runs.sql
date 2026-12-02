CREATE TABLE structure_runs (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL CHECK (length(trim(run_id)) BETWEEN 1 AND 512),
    client_request_key TEXT NOT NULL CHECK (length(trim(client_request_key)) BETWEEN 1 AND 512),
    request_schema TEXT NOT NULL CHECK (length(trim(request_schema)) BETWEEN 1 AND 512),
    request_sha256 TEXT NOT NULL CHECK (
        length(request_sha256) = 64 AND request_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    request_json TEXT NOT NULL CHECK (
        length(CAST(request_json AS BLOB)) <= 262144
        AND json_valid(request_json) AND json_type(request_json) = 'object'
        AND COALESCE(json_extract(request_json, '$.caseId') = case_id, 0)
    ),
    engine_version TEXT NOT NULL CHECK (length(trim(engine_version)) BETWEEN 1 AND 512),
    policy_version TEXT NOT NULL CHECK (length(trim(policy_version)) BETWEEN 1 AND 512),
    job_id TEXT CHECK (job_id IS NULL OR length(trim(job_id)) BETWEEN 1 AND 512),
    state TEXT NOT NULL CHECK (
        state IN ('queued','running','succeeded','partial','failed','cancelled','interrupted')
    ),
    current_attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    attempt_number INTEGER NOT NULL CHECK (attempt_number BETWEEN 1 AND 2147483647),
    event_sequence INTEGER NOT NULL DEFAULT 0 CHECK (
        typeof(event_sequence) = 'integer' AND event_sequence BETWEEN 0 AND 9223372036854775807
    ),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, run_id),
    UNIQUE (case_id, client_request_key),
    FOREIGN KEY (case_id, run_id, current_attempt_id, owner_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id, owner_id)
        DEFERRABLE INITIALLY DEFERRED
);

CREATE TABLE structure_run_attempts (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL CHECK (length(trim(attempt_id)) BETWEEN 1 AND 512),
    owner_id TEXT NOT NULL CHECK (length(trim(owner_id)) BETWEEN 1 AND 512),
    attempt_number INTEGER NOT NULL CHECK (attempt_number BETWEEN 1 AND 2147483647),
    activity_run_id TEXT NOT NULL CHECK (length(trim(activity_run_id)) > 0),
    state TEXT NOT NULL CHECK (
        state IN ('queued','running','succeeded','partial','failed','cancelled','interrupted')
    ),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, run_id, attempt_id),
    UNIQUE (case_id, run_id, attempt_id, owner_id),
    UNIQUE (case_id, run_id, attempt_number),
    UNIQUE (case_id, activity_run_id),
    FOREIGN KEY (case_id, run_id) REFERENCES structure_runs(case_id, run_id) ON DELETE CASCADE
);

CREATE INDEX idx_structure_runs_recovery ON structure_runs(case_id, state, run_id);

CREATE TABLE structure_run_activity_definitions (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    work_key TEXT NOT NULL CHECK (length(trim(work_key)) BETWEEN 1 AND 512),
    definition_sha256 TEXT NOT NULL CHECK (
        length(definition_sha256) = 64 AND definition_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    definition_json TEXT NOT NULL CHECK (
        length(CAST(definition_json AS BLOB)) <= 262144
        AND json_valid(definition_json) AND json_type(definition_json) = 'object'
    ),
    PRIMARY KEY (case_id, run_id, work_key),
    FOREIGN KEY (case_id, run_id) REFERENCES structure_runs(case_id, run_id) ON DELETE CASCADE
);

CREATE TABLE structure_run_activity_dependencies (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    work_key TEXT NOT NULL,
    dependency_key TEXT NOT NULL CHECK (dependency_key <> work_key),
    PRIMARY KEY (case_id, run_id, work_key, dependency_key),
    FOREIGN KEY (case_id, run_id, work_key)
        REFERENCES structure_run_activity_definitions(case_id, run_id, work_key) ON DELETE CASCADE,
    FOREIGN KEY (case_id, run_id, dependency_key)
        REFERENCES structure_run_activity_definitions(case_id, run_id, work_key)
);

CREATE INDEX idx_structure_run_dependants
    ON structure_run_activity_dependencies(case_id, run_id, dependency_key, work_key);

CREATE TABLE structure_run_activity_links (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    work_key TEXT NOT NULL,
    activity_run_id TEXT NOT NULL,
    event_sequence INTEGER NOT NULL CHECK (event_sequence > 0),
    PRIMARY KEY (case_id, run_id, attempt_id, work_key),
    UNIQUE (case_id, run_id, event_sequence),
    FOREIGN KEY (case_id, run_id, attempt_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id) ON DELETE CASCADE,
    FOREIGN KEY (case_id, run_id, work_key)
        REFERENCES structure_run_activity_definitions(case_id, run_id, work_key),
    FOREIGN KEY (case_id, activity_run_id, work_key)
        REFERENCES structure_activities(case_id, run_id, work_key) ON DELETE CASCADE
);

CREATE TABLE structure_run_targets (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    target_id TEXT NOT NULL CHECK (length(trim(target_id)) BETWEEN 1 AND 512),
    result_json TEXT NOT NULL CHECK (
        length(CAST(result_json AS BLOB)) <= 262144
        AND json_valid(result_json) AND json_type(result_json) = 'object'
        AND COALESCE(json_extract(result_json, '$.targetId') = target_id, 0)
    ),
    event_sequence INTEGER NOT NULL CHECK (event_sequence > 0),
    PRIMARY KEY (case_id, run_id, attempt_id, target_id),
    UNIQUE (case_id, run_id, event_sequence),
    FOREIGN KEY (case_id, run_id, attempt_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id) ON DELETE CASCADE
);

CREATE INDEX idx_structure_run_targets_page
    ON structure_run_targets(case_id, run_id, attempt_id, event_sequence);

CREATE TABLE structure_run_activity_checkpoints (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    work_key TEXT NOT NULL,
    checkpoint_id TEXT NOT NULL CHECK (length(trim(checkpoint_id)) BETWEEN 1 AND 512),
    checkpoint_json TEXT NOT NULL CHECK (
        length(CAST(checkpoint_json AS BLOB)) <= 262144
        AND json_valid(checkpoint_json) AND json_type(checkpoint_json) = 'object'
    ),
    event_sequence INTEGER NOT NULL CHECK (event_sequence > 0),
    PRIMARY KEY (case_id, run_id, attempt_id, work_key, checkpoint_id),
    FOREIGN KEY (case_id, run_id, attempt_id, work_key)
        REFERENCES structure_run_activity_links(case_id, run_id, attempt_id, work_key)
        ON DELETE CASCADE
);

CREATE INDEX idx_structure_run_checkpoint_latest
    ON structure_run_activity_checkpoints(case_id, run_id, attempt_id, work_key, event_sequence);

CREATE TABLE structure_run_events (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    sequence INTEGER NOT NULL CHECK (typeof(sequence) = 'integer' AND sequence > 0),
    attempt_id TEXT NOT NULL,
    work_key TEXT CHECK (work_key IS NULL OR length(trim(work_key)) BETWEEN 1 AND 512),
    event_json TEXT NOT NULL CHECK (
        length(CAST(event_json AS BLOB)) <= 4096
        AND json_valid(event_json) AND json_type(event_json) = 'object'
    ),
    PRIMARY KEY (case_id, run_id, sequence),
    FOREIGN KEY (case_id, run_id, attempt_id)
        REFERENCES structure_run_attempts(case_id, run_id, attempt_id) ON DELETE CASCADE
);

CREATE INDEX idx_structure_run_activity_events
    ON structure_run_events(case_id,run_id,attempt_id,work_key,sequence);

CREATE TRIGGER structure_run_request_immutable
BEFORE UPDATE ON structure_runs
WHEN NEW.case_id IS NOT OLD.case_id OR NEW.run_id IS NOT OLD.run_id
    OR NEW.client_request_key IS NOT OLD.client_request_key
    OR NEW.request_schema IS NOT OLD.request_schema
    OR NEW.request_sha256 IS NOT OLD.request_sha256 OR NEW.request_json IS NOT OLD.request_json
    OR NEW.engine_version IS NOT OLD.engine_version OR NEW.policy_version IS NOT OLD.policy_version
    OR NEW.job_id IS NOT OLD.job_id OR NEW.created_at IS NOT OLD.created_at
BEGIN
    SELECT RAISE(ABORT, 'structure run request binding is immutable');
END;

CREATE TRIGGER structure_run_state_transition
BEFORE UPDATE ON structure_runs
WHEN (NEW.current_attempt_id = OLD.current_attempt_id AND (
    NEW.owner_id <> OLD.owner_id OR NEW.attempt_number <> OLD.attempt_number
    OR (NEW.state <> OLD.state AND NOT (
        (OLD.state = 'queued' AND NEW.state IN ('running','failed','cancelled','interrupted'))
        OR (OLD.state = 'running' AND NEW.state IN (
            'succeeded','partial','failed','cancelled','interrupted'
        ))
    ))
)) OR (NEW.current_attempt_id <> OLD.current_attempt_id AND NOT (
    OLD.state IN ('partial','failed','cancelled','interrupted')
    AND NEW.state = 'queued' AND NEW.attempt_number = OLD.attempt_number + 1
)) OR NEW.event_sequence < OLD.event_sequence
    OR NEW.event_sequence > OLD.event_sequence + 1
BEGIN
    SELECT RAISE(ABORT, 'structure run state or owner transition is invalid');
END;

CREATE TRIGGER structure_run_attempt_identity_immutable
BEFORE UPDATE ON structure_run_attempts
WHEN NEW.case_id IS NOT OLD.case_id OR NEW.run_id IS NOT OLD.run_id
    OR NEW.attempt_id IS NOT OLD.attempt_id OR NEW.owner_id IS NOT OLD.owner_id
    OR NEW.attempt_number IS NOT OLD.attempt_number
    OR NEW.activity_run_id IS NOT OLD.activity_run_id OR NEW.created_at IS NOT OLD.created_at
BEGIN
    SELECT RAISE(ABORT, 'structure run attempt identity is immutable');
END;

CREATE TRIGGER structure_run_attempt_state_transition
BEFORE UPDATE OF state ON structure_run_attempts
WHEN NOT (
    (OLD.state = 'queued' AND NEW.state IN ('running','failed','cancelled','interrupted'))
    OR (OLD.state = 'running' AND NEW.state IN (
        'succeeded','partial','failed','cancelled','interrupted'
    ))
)
BEGIN
    SELECT RAISE(ABORT, 'structure run attempt state transition is invalid');
END;

CREATE TRIGGER structure_run_definition_immutable
BEFORE UPDATE ON structure_run_activity_definitions
BEGIN
    SELECT RAISE(ABORT, 'structure run activity definition is immutable');
END;

CREATE TRIGGER structure_run_dependency_immutable
BEFORE UPDATE ON structure_run_activity_dependencies
BEGIN
    SELECT RAISE(ABORT, 'structure run activity dependency is immutable');
END;

CREATE TRIGGER structure_run_activity_link_owner
BEFORE INSERT ON structure_run_activity_links
WHEN NOT EXISTS (
    SELECT 1 FROM structure_run_attempts AS attempt
    JOIN structure_activities AS activity ON activity.case_id = attempt.case_id
        AND activity.run_id = attempt.activity_run_id
        AND activity.attempt_id = attempt.attempt_id AND activity.owner_id = attempt.owner_id
    JOIN structure_run_activity_definitions AS definition ON definition.case_id = attempt.case_id
        AND definition.run_id = attempt.run_id AND definition.work_key = activity.work_key
        AND definition.definition_sha256 = activity.definition_sha256
    WHERE attempt.case_id = NEW.case_id AND attempt.run_id = NEW.run_id
        AND attempt.attempt_id = NEW.attempt_id AND attempt.activity_run_id = NEW.activity_run_id
        AND activity.work_key = NEW.work_key
)
BEGIN
    SELECT RAISE(ABORT, 'structure run activity does not belong to its attempt');
END;

CREATE TRIGGER structure_run_activity_link_immutable
BEFORE UPDATE ON structure_run_activity_links
BEGIN
    SELECT RAISE(ABORT, 'structure run activity link is immutable');
END;

CREATE TRIGGER structure_run_target_immutable
BEFORE UPDATE ON structure_run_targets
BEGIN
    SELECT RAISE(ABORT, 'structure run target result is immutable');
END;

CREATE TRIGGER structure_run_checkpoint_immutable
BEFORE UPDATE ON structure_run_activity_checkpoints
BEGIN
    SELECT RAISE(ABORT, 'structure run activity checkpoint is immutable');
END;

CREATE TRIGGER structure_run_event_immutable
BEFORE UPDATE ON structure_run_events
BEGIN
    SELECT RAISE(ABORT, 'structure run events are immutable');
END;
