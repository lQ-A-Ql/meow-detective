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
