CREATE INDEX idx_structure_runs_job
    ON structure_runs(job_id,case_id,run_id) WHERE job_id IS NOT NULL;

CREATE TABLE structure_run_cancellations (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    target_id TEXT NOT NULL CHECK (length(target_id) <= 512),
    scope_kind TEXT NOT NULL CHECK (
        (scope_kind = 'run' AND target_id = '')
        OR (scope_kind = 'target' AND length(trim(target_id)) BETWEEN 1 AND 512)
    ),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id,run_id,attempt_id,target_id),
    FOREIGN KEY (case_id,run_id,attempt_id,owner_id)
        REFERENCES structure_run_attempts(case_id,run_id,attempt_id,owner_id) ON DELETE CASCADE
);

CREATE TABLE structure_run_retry_intents (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    previous_attempt_id TEXT NOT NULL CHECK (previous_attempt_id <> attempt_id),
    previous_owner_id TEXT NOT NULL,
    previous_state TEXT NOT NULL CHECK (
        previous_state IN ('partial','failed','cancelled','interrupted')
    ),
    client_request_key TEXT NOT NULL CHECK (
        length(trim(client_request_key)) BETWEEN 1 AND 512
    ),
    scope_json TEXT NOT NULL CHECK (
        length(CAST(scope_json AS BLOB)) BETWEEN 2 AND 262144
        AND json_valid(scope_json) AND json_type(scope_json) = 'object'
        AND COALESCE((
            (json_extract(scope_json,'$.kind') = 'run'
                AND json_type(scope_json,'$.targetIds') IS NULL)
            OR (json_extract(scope_json,'$.kind') = 'targets'
                AND json_type(scope_json,'$.targetIds') = 'array'
                AND json_array_length(scope_json,'$.targetIds') BETWEEN 1 AND 4096)
        ), 0)
    ),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id,run_id,attempt_id),
    UNIQUE (case_id,run_id,client_request_key),
    FOREIGN KEY (case_id,run_id,attempt_id,owner_id)
        REFERENCES structure_run_attempts(case_id,run_id,attempt_id,owner_id) ON DELETE CASCADE,
    FOREIGN KEY (case_id,run_id,previous_attempt_id,previous_owner_id)
        REFERENCES structure_run_attempts(case_id,run_id,attempt_id,owner_id) ON DELETE CASCADE
);

CREATE TRIGGER structure_run_cancellation_owner
BEFORE INSERT ON structure_run_cancellations
WHEN NOT EXISTS (
    SELECT 1 FROM structure_runs AS run
    JOIN structure_run_attempts AS attempt
        ON attempt.case_id=run.case_id AND attempt.run_id=run.run_id
            AND attempt.attempt_id=run.current_attempt_id AND attempt.owner_id=run.owner_id
    WHERE run.case_id=NEW.case_id AND run.run_id=NEW.run_id
        AND run.current_attempt_id=NEW.attempt_id AND run.owner_id=NEW.owner_id
        AND run.state IN ('queued','running') AND attempt.state=run.state
)
BEGIN
    SELECT RAISE(ABORT, 'structure cancellation lost its current attempt owner');
END;

CREATE TRIGGER structure_run_retry_owner
BEFORE INSERT ON structure_run_retry_intents
WHEN NOT EXISTS (
    SELECT 1 FROM structure_runs AS run
    JOIN structure_run_attempts AS attempt
        ON attempt.case_id=run.case_id AND attempt.run_id=run.run_id
            AND attempt.attempt_id=run.current_attempt_id AND attempt.owner_id=run.owner_id
    JOIN structure_run_attempts AS previous
        ON previous.case_id=run.case_id AND previous.run_id=run.run_id
            AND previous.attempt_id=NEW.previous_attempt_id
            AND previous.owner_id=NEW.previous_owner_id
    WHERE run.case_id=NEW.case_id AND run.run_id=NEW.run_id
        AND run.current_attempt_id=NEW.attempt_id AND run.owner_id=NEW.owner_id
        AND run.state='queued' AND attempt.state='queued'
        AND previous.state=NEW.previous_state
        AND attempt.attempt_number=previous.attempt_number+1
)
BEGIN
    SELECT RAISE(ABORT, 'structure retry intent does not bind adjacent owned attempts');
END;

CREATE TRIGGER structure_run_cancellation_no_update
BEFORE UPDATE ON structure_run_cancellations
BEGIN
    SELECT RAISE(ABORT, 'structure cancellation intents are immutable');
END;

CREATE TRIGGER structure_run_cancellation_no_replace
BEFORE INSERT ON structure_run_cancellations
WHEN EXISTS (
    SELECT 1 FROM structure_run_cancellations
    WHERE case_id=NEW.case_id AND run_id=NEW.run_id
        AND attempt_id=NEW.attempt_id AND target_id=NEW.target_id
)
BEGIN
    SELECT RAISE(ABORT, 'structure cancellation identity is already recorded');
END;

CREATE TRIGGER structure_run_cancellation_no_delete
BEFORE DELETE ON structure_run_cancellations
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN
    SELECT RAISE(ABORT, 'structure cancellation intents cannot be deleted');
END;

CREATE TRIGGER structure_run_retry_no_update
BEFORE UPDATE ON structure_run_retry_intents
BEGIN
    SELECT RAISE(ABORT, 'structure retry intents are immutable');
END;

CREATE TRIGGER structure_run_retry_no_replace
BEFORE INSERT ON structure_run_retry_intents
WHEN EXISTS (
    SELECT 1 FROM structure_run_retry_intents
    WHERE case_id=NEW.case_id AND run_id=NEW.run_id
        AND (attempt_id=NEW.attempt_id OR client_request_key=NEW.client_request_key)
)
BEGIN
    SELECT RAISE(ABORT, 'structure retry identity is already recorded');
END;

CREATE TRIGGER structure_run_retry_no_delete
BEFORE DELETE ON structure_run_retry_intents
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN
    SELECT RAISE(ABORT, 'structure retry intents cannot be deleted');
END;
