DROP TRIGGER structure_run_state_transition;
CREATE TRIGGER structure_run_state_transition
BEFORE UPDATE ON structure_runs
WHEN (NEW.current_attempt_id = OLD.current_attempt_id AND (
    NEW.owner_id <> OLD.owner_id OR NEW.attempt_number <> OLD.attempt_number
    OR (NEW.state <> OLD.state AND NOT (
        (OLD.state = 'queued' AND NEW.state IN ('running','failed','cancelled','interrupted'))
        OR (OLD.state = 'running' AND NEW.state IN ('succeeded','partial','failed','cancelled','interrupted'))
        OR (OLD.state = 'interrupted' AND NEW.state = 'queued')
    ))
)) OR (NEW.current_attempt_id <> OLD.current_attempt_id AND NOT (
    OLD.state IN ('partial','failed','cancelled','interrupted')
    AND NEW.state = 'queued' AND NEW.attempt_number = OLD.attempt_number + 1
)) OR NEW.event_sequence < OLD.event_sequence OR NEW.event_sequence > OLD.event_sequence + 1
BEGIN SELECT RAISE(ABORT, 'structure run state or owner transition is invalid'); END;

DROP TRIGGER structure_run_attempt_state_transition;
CREATE TRIGGER structure_run_attempt_state_transition
BEFORE UPDATE OF state ON structure_run_attempts
WHEN NOT (
    (OLD.state = 'queued' AND NEW.state IN ('running','failed','cancelled','interrupted'))
    OR (OLD.state = 'running' AND NEW.state IN ('succeeded','partial','failed','cancelled','interrupted'))
    OR (OLD.state = 'interrupted' AND NEW.state = 'queued')
)
BEGIN SELECT RAISE(ABORT, 'structure run attempt state transition is invalid'); END;

CREATE TABLE structure_run_resume_requests (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    client_request_key TEXT NOT NULL CHECK(length(trim(client_request_key)) BETWEEN 1 AND 512),
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    PRIMARY KEY(case_id,run_id,client_request_key),
    FOREIGN KEY(case_id,run_id,attempt_id,owner_id)
        REFERENCES structure_run_attempts(case_id,run_id,attempt_id,owner_id) ON DELETE CASCADE
);
