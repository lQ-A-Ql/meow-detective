-- Cancel a single empty unstarted preparation-failure attempt without weakening
-- ordinary state transitions. The repo changes Run and attempt within one immediate
-- transaction while both are still Interrupted; the second update verifies the first.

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
    OLD.state IN ('partial','failed','cancelled','interrupted')
    AND NEW.state = 'queued' AND NEW.attempt_number = OLD.attempt_number + 1
)) OR NEW.event_sequence < OLD.event_sequence OR NEW.event_sequence > OLD.event_sequence + 1
BEGIN SELECT RAISE(ABORT, 'structure run state or owner transition is invalid'); END;

DROP TRIGGER structure_run_attempt_state_transition;
CREATE TRIGGER structure_run_attempt_state_transition
BEFORE UPDATE OF state ON structure_run_attempts
WHEN NOT (
    (OLD.state = 'queued' AND NEW.state IN ('running','failed','cancelled','interrupted'))
    OR (OLD.state = 'interrupted' AND NEW.state = 'cancelled' AND EXISTS (
            SELECT 1 FROM structure_runs AS run
            JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
                AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
            JOIN jobs AS job ON job.id=run.job_id AND job.case_id=run.case_id
            WHERE run.case_id=OLD.case_id AND run.run_id=OLD.run_id
                AND run.current_attempt_id=OLD.attempt_id AND run.owner_id=OLD.owner_id
                AND attempt.owner_id=OLD.owner_id AND attempt.attempt_number=run.attempt_number
                AND run.state='cancelled'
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
)
BEGIN SELECT RAISE(ABORT, 'structure run attempt state transition is invalid'); END;

-- The full-Run intent is inserted before the guarded state transition.
DROP TRIGGER structure_run_cancellation_owner;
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
) AND NOT EXISTS (
    SELECT 1 FROM structure_runs AS run
    JOIN structure_run_attempts AS attempt
        ON attempt.case_id=run.case_id AND attempt.run_id=run.run_id
            AND attempt.attempt_id=run.current_attempt_id AND attempt.owner_id=run.owner_id
    JOIN jobs AS job ON job.id=run.job_id AND job.case_id=run.case_id
    WHERE run.case_id=NEW.case_id AND run.run_id=NEW.run_id
        AND run.current_attempt_id=NEW.attempt_id AND run.owner_id=NEW.owner_id
        AND attempt.attempt_number=run.attempt_number
        AND run.state='interrupted' AND attempt.state='interrupted'
        AND attempt.recovery_stage='preparation' AND attempt.recovery_code IS NOT NULL
        AND NEW.scope_kind='run' AND NEW.target_id=''
        AND job.status='failed' AND job.started_at IS NULL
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
)
BEGIN
    SELECT RAISE(ABORT, 'structure cancellation lost its current attempt owner');
END;
