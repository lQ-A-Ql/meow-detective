-- One predicate for the UI and the guarded write transition.
CREATE VIEW structure_regenerable_attempts AS
SELECT run.case_id,run.run_id,attempt.attempt_id,attempt.owner_id
FROM structure_runs AS run
JOIN structure_run_attempts AS attempt
    ON run.case_id=attempt.case_id AND run.run_id=attempt.run_id
        AND run.current_attempt_id=attempt.attempt_id AND run.owner_id=attempt.owner_id
JOIN jobs AS job ON job.case_id=run.case_id AND job.id=run.job_id
WHERE run.state='succeeded' AND attempt.state='succeeded'
    AND run.attempt_number=attempt.attempt_number
    AND job.status='failed'
    AND attempt.recovery_stage='publication'
    AND attempt.recovery_code IN ('result_missing','result_invalid')
    AND NOT EXISTS (
        SELECT 1 FROM structure_run_attempt_publications AS publication
        WHERE publication.case_id=run.case_id AND publication.run_id=run.run_id
            AND publication.attempt_id=attempt.attempt_id AND publication.status='published'
    );

DROP TRIGGER structure_run_retry_owner;
DROP TRIGGER structure_run_retry_no_update;
DROP TRIGGER structure_run_retry_no_replace;
DROP TRIGGER structure_run_retry_no_delete;

ALTER TABLE structure_run_retry_intents RENAME TO structure_run_previous_retry_intents;

CREATE TABLE structure_run_retry_intents (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    previous_attempt_id TEXT NOT NULL CHECK (previous_attempt_id <> attempt_id),
    previous_owner_id TEXT NOT NULL,
    previous_state TEXT NOT NULL CHECK (
        previous_state IN ('partial','failed','cancelled','interrupted','succeeded')
    ),
    client_request_key TEXT NOT NULL CHECK (
        length(trim(client_request_key)) BETWEEN 1 AND 512
    ),
    scope_json TEXT NOT NULL CHECK (
        length(CAST(scope_json AS BLOB)) BETWEEN 2 AND 262144
        AND json_valid(scope_json) AND json_type(scope_json) = 'object'
        AND (previous_state<>'succeeded' OR json_extract(scope_json,'$.kind')='run')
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

INSERT INTO structure_run_retry_intents SELECT * FROM structure_run_previous_retry_intents;

DROP TABLE structure_run_previous_retry_intents;

CREATE INDEX idx_structure_superseded_result_attempt
    ON structure_run_retry_intents(case_id,run_id,previous_attempt_id,previous_owner_id)
    WHERE previous_state='succeeded';

CREATE VIEW structure_superseded_result_attempts AS
SELECT case_id,run_id,previous_attempt_id AS attempt_id,previous_owner_id AS owner_id
FROM structure_run_retry_intents WHERE previous_state='succeeded';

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

DROP TRIGGER structure_run_state_transition;
CREATE TRIGGER structure_run_state_transition
BEFORE UPDATE ON structure_runs
WHEN (NEW.current_attempt_id = OLD.current_attempt_id AND (
    NEW.owner_id <> OLD.owner_id OR NEW.attempt_number <> OLD.attempt_number
    OR (NEW.state <> OLD.state AND NOT (
        (OLD.state = 'queued' AND NEW.state IN ('running','failed','cancelled','interrupted'))
        OR (OLD.state = 'interrupted' AND NEW.state = 'cancelled' AND EXISTS (
            SELECT 1 FROM structure_runs AS run
            JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
                AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
            JOIN jobs AS job ON job.id=run.job_id AND job.case_id=run.case_id
            WHERE run.case_id=OLD.case_id AND run.run_id=OLD.run_id
                AND run.current_attempt_id=OLD.current_attempt_id AND run.owner_id=OLD.owner_id
                AND attempt.owner_id=OLD.owner_id AND attempt.attempt_number=run.attempt_number
                AND run.state='interrupted'
                AND attempt.state='interrupted'
                AND attempt.recovery_stage='preparation' AND attempt.recovery_code IS NOT NULL
                AND job.status='failed' AND job.started_at IS NULL
                AND EXISTS(SELECT 1 FROM structure_run_cancellations AS cancel
                    WHERE cancel.case_id=run.case_id AND cancel.run_id=run.run_id
                        AND cancel.attempt_id=run.current_attempt_id AND cancel.owner_id=run.owner_id
                        AND cancel.scope_kind='run' AND cancel.target_id='')
                AND NOT EXISTS(SELECT 1 FROM structure_run_activity_links AS content
                    WHERE content.case_id=run.case_id AND content.run_id=run.run_id
                        AND content.attempt_id=run.current_attempt_id)
                AND NOT EXISTS(SELECT 1 FROM structure_activities AS content
                    WHERE content.case_id=run.case_id AND content.run_id=attempt.activity_run_id)
                AND NOT EXISTS(SELECT 1 FROM structure_run_inputs AS content
                    WHERE content.case_id=run.case_id AND content.run_id=run.run_id
                        AND content.attempt_id=run.current_attempt_id)
                AND NOT EXISTS(SELECT 1 FROM structure_run_targets AS content
                    WHERE content.case_id=run.case_id AND content.run_id=run.run_id
                        AND content.attempt_id=run.current_attempt_id)
                AND NOT EXISTS(SELECT 1 FROM structure_run_activity_checkpoints AS content
                    WHERE content.case_id=run.case_id AND content.run_id=run.run_id
                        AND content.attempt_id=run.current_attempt_id)
                AND NOT EXISTS(SELECT 1 FROM structure_receipts AS content
                    WHERE content.case_id=run.case_id AND content.run_id=run.run_id
                        AND content.attempt_id=run.current_attempt_id)
                AND NOT EXISTS(SELECT 1 FROM structure_run_attempt_outcomes AS content
                    WHERE content.case_id=run.case_id AND content.run_id=run.run_id
                        AND content.attempt_id=run.current_attempt_id)
                AND NOT EXISTS(SELECT 1 FROM structure_run_attempt_publications AS content
                    WHERE content.case_id=run.case_id AND content.run_id=run.run_id
                        AND content.attempt_id=run.current_attempt_id)
        ))
        OR (OLD.state = 'running' AND NEW.state IN ('succeeded','partial','failed','cancelled','interrupted'))
        OR (OLD.state = 'interrupted' AND NEW.state = 'queued')
    ))
)) OR (NEW.current_attempt_id <> OLD.current_attempt_id AND NOT (
    (OLD.state IN ('partial','failed','cancelled','interrupted') OR EXISTS (
        SELECT 1 FROM structure_regenerable_attempts
        WHERE case_id=OLD.case_id AND run_id=OLD.run_id
            AND attempt_id=OLD.current_attempt_id AND owner_id=OLD.owner_id
    ))
    AND NEW.state = 'queued' AND NEW.attempt_number = OLD.attempt_number + 1
)) OR NEW.event_sequence < OLD.event_sequence OR NEW.event_sequence > OLD.event_sequence + 1
BEGIN SELECT RAISE(ABORT, 'structure run state or owner transition is invalid'); END;
