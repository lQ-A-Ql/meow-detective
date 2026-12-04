CREATE TABLE structure_runs_new (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL CHECK (length(trim(run_id)) BETWEEN 1 AND 512),
    client_request_key TEXT NOT NULL CHECK (length(trim(client_request_key)) BETWEEN 1 AND 512),
    request_schema TEXT NOT NULL CHECK (length(trim(request_schema)) BETWEEN 1 AND 512),
    request_sha256 TEXT NOT NULL CHECK (
        length(request_sha256) = 64 AND request_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    request_json TEXT NOT NULL CHECK (
        length(CAST(request_json AS BLOB)) <= 1048576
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

INSERT INTO structure_runs_new (
    rowid, case_id, run_id, client_request_key, request_schema, request_sha256,
    request_json, engine_version, policy_version, job_id, state, current_attempt_id,
    owner_id, attempt_number, event_sequence, created_at
)
SELECT rowid, case_id, run_id, client_request_key, request_schema, request_sha256,
    request_json, engine_version, policy_version, job_id, state, current_attempt_id,
    owner_id, attempt_number, event_sequence, created_at
FROM structure_runs;

DROP TABLE structure_runs;
ALTER TABLE structure_runs_new RENAME TO structure_runs;

CREATE INDEX idx_structure_runs_recovery ON structure_runs(case_id, state, run_id);
CREATE INDEX idx_structure_runs_job
    ON structure_runs(job_id,case_id,run_id) WHERE job_id IS NOT NULL;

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
