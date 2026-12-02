CREATE TABLE structure_run_inputs (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT CHECK (sequence > 0),
    case_id TEXT NOT NULL CHECK (length(trim(case_id)) BETWEEN 1 AND 512),
    run_id TEXT NOT NULL CHECK (length(trim(run_id)) BETWEEN 1 AND 512),
    attempt_id TEXT NOT NULL CHECK (length(trim(attempt_id)) BETWEEN 1 AND 512),
    owner_id TEXT NOT NULL CHECK (length(trim(owner_id)) BETWEEN 1 AND 512),
    intake_owner_id TEXT NOT NULL CHECK (length(trim(intake_owner_id)) BETWEEN 1 AND 1024),
    ticket_id TEXT NOT NULL CHECK (length(trim(ticket_id)) BETWEEN 1 AND 1024),
    work_key TEXT NOT NULL CHECK (length(trim(work_key)) BETWEEN 1 AND 512),
    input_subject_id TEXT NOT NULL CHECK (length(trim(input_subject_id)) BETWEEN 1 AND 512),
    definition_sha256 TEXT NOT NULL CHECK (
        length(definition_sha256) = 64 AND definition_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    result_sha256 TEXT NOT NULL CHECK (
        length(result_sha256) = 64 AND result_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    definition_json TEXT NOT NULL CHECK (
        length(CAST(definition_json AS BLOB)) BETWEEN 2 AND 262144
        AND json_valid(definition_json) AND json_type(definition_json) = 'object'
        AND COALESCE(json_extract(definition_json,'$.kind') = 'source_bootstrap', 0)
        AND COALESCE(json_extract(definition_json,'$.schemaVersion') = 1, 0)
        AND COALESCE(json_extract(definition_json,'$.stage') = 'source_freeze', 0)
        AND COALESCE(json_extract(definition_json,'$.inputSubjectId') = input_subject_id, 0)
        AND COALESCE(json_extract(definition_json,'$.bootstrap.input.caseId') = case_id, 0)
        AND COALESCE(json_extract(definition_json,'$.bootstrap.input.ticketId') = ticket_id, 0)
    ),
    activity_event_sequence INTEGER NOT NULL CHECK (activity_event_sequence > 0),
    result_kind TEXT NOT NULL CHECK (result_kind IN ('frozen','observed','failed')),
    result_json TEXT NOT NULL CHECK (
        length(CAST(result_json AS BLOB)) BETWEEN 2 AND 262144
        AND json_valid(result_json) AND json_type(result_json) = 'object'
        AND COALESCE(json_extract(result_json,'$.state') = result_kind, 0)
        AND (
            (result_kind IN ('frozen','observed')
                AND json_type(result_json,'$.receipt') IS 'object'
                AND json_type(result_json,'$.failure') IS NULL
                AND json_type(result_json,'$.definition') IS NULL
                AND COALESCE(json_extract(result_json,'$.receipt.ownerId') = intake_owner_id, 0)
                AND COALESCE(json_extract(result_json,'$.receipt.definition.input.caseId') = case_id, 0)
                AND COALESCE(json_extract(result_json,'$.receipt.definition.input.ticketId') = ticket_id, 0)
                AND COALESCE(json_extract(result_json,'$.receipt.capture.source.caseId') = case_id, 0)
                AND COALESCE(
                    typeof(json_extract(result_json,'$.receipt.capture.source.revision')) = 'integer'
                    AND json_extract(result_json,'$.receipt.capture.source.revision') > 0,
                    0
                ))
            OR (result_kind = 'failed'
                AND json_type(result_json,'$.receipt') IS NULL
                AND json_type(result_json,'$.failure') IS 'object'
                AND json_type(result_json,'$.definition') IS 'object'
                AND COALESCE(json_extract(result_json,'$.definition.input.caseId') = case_id, 0)
                AND COALESCE(json_extract(result_json,'$.definition.input.ticketId') = ticket_id, 0))
        )
    ),
    CHECK (length(CAST(definition_json AS BLOB)) + length(CAST(result_json AS BLOB)) <= 262144),
    UNIQUE(case_id,run_id,attempt_id,ticket_id),
    UNIQUE(case_id,run_id,attempt_id,work_key),
    FOREIGN KEY (case_id,run_id)
        REFERENCES structure_runs(case_id,run_id) ON DELETE CASCADE,
    FOREIGN KEY (case_id,run_id,attempt_id,owner_id)
        REFERENCES structure_run_attempts(case_id,run_id,attempt_id,owner_id) ON DELETE CASCADE
);

CREATE INDEX idx_structure_run_inputs_page
    ON structure_run_inputs(case_id,run_id,attempt_id,owner_id,sequence);

CREATE TRIGGER structure_run_input_insert_owner
BEFORE INSERT ON structure_run_inputs
WHEN NOT EXISTS (
    SELECT 1 FROM structure_runs AS run
    JOIN structure_run_attempts AS attempt ON attempt.case_id = run.case_id
        AND attempt.run_id = run.run_id AND attempt.attempt_id = run.current_attempt_id
    JOIN structure_run_activity_links AS link ON link.case_id = run.case_id
        AND link.run_id = run.run_id AND link.attempt_id = attempt.attempt_id
        AND link.activity_run_id = attempt.activity_run_id
    JOIN structure_run_activity_definitions AS definition ON definition.case_id = link.case_id
        AND definition.run_id = link.run_id AND definition.work_key = link.work_key
    JOIN structure_activities AS activity ON activity.case_id = link.case_id
        AND activity.run_id = link.activity_run_id AND activity.work_key = link.work_key
    WHERE run.case_id = NEW.case_id AND run.run_id = NEW.run_id
        AND run.current_attempt_id = NEW.attempt_id AND run.owner_id = NEW.owner_id
        AND run.state = 'running' AND attempt.owner_id = NEW.owner_id AND attempt.state = 'running'
        AND link.work_key = NEW.work_key
        AND activity.attempt_id = NEW.attempt_id AND activity.owner_id = NEW.owner_id
        AND activity.target_id = NEW.input_subject_id
        AND activity.definition_sha256 = NEW.definition_sha256
        AND definition.definition_sha256 = NEW.definition_sha256
        AND json_extract(definition.definition_json,'$.kind') = 'source_bootstrap'
        AND json_extract(definition.definition_json,'$.stage') = 'source_freeze'
        AND json_extract(definition.definition_json,'$.inputSubjectId') = NEW.input_subject_id
        AND json_extract(definition.definition_json,'$.bootstrap.input.ticketId') = NEW.ticket_id
        AND json_extract(definition.definition_json,'$.bootstrap.requestSha256') = run.request_sha256
        AND EXISTS (
            SELECT 1 FROM structure_run_events AS event
            WHERE event.case_id = NEW.case_id AND event.run_id = NEW.run_id
                AND event.attempt_id = NEW.attempt_id AND event.work_key = NEW.work_key
                AND event.sequence = NEW.activity_event_sequence
                AND json_extract(event.event_json,'$.kind') = 'activity_state_changed'
                AND json_extract(event.event_json,'$.state') = activity.state
        )
        AND (
            (NEW.result_kind IN ('frozen','observed') AND activity.state = 'succeeded'
                AND activity.output_receipt = json_extract(NEW.result_json,'$.receipt.id'))
            OR (NEW.result_kind = 'failed'
                AND ((json_extract(NEW.result_json,'$.failure.kind') = 'cancelled'
                        AND activity.state = 'cancelled')
                    OR (json_extract(NEW.result_json,'$.failure.kind') <> 'cancelled'
                        AND activity.state IN ('failed','blocked')))
                AND json(activity.failure_json) = json(json_extract(NEW.result_json,'$.failure')))
        )
)
BEGIN
    SELECT RAISE(ABORT, 'structure run input does not match its completed activity');
END;

CREATE TRIGGER structure_run_input_insert_intake
BEFORE INSERT ON structure_run_inputs
WHEN NOT EXISTS (
    SELECT 1 FROM structure_intakes AS intake
    WHERE intake.case_id = NEW.case_id AND intake.ticket_id = NEW.ticket_id
        AND intake.owner_id = NEW.intake_owner_id AND intake.state = NEW.result_kind
        AND (
            (NEW.result_kind IN ('frozen','observed')
                AND json(intake.capture_json) = json(json_extract(NEW.result_json,'$.receipt.capture'))
                AND intake.source_id = json_extract(NEW.result_json,'$.receipt.definition.input.sourceId')
                AND intake.acquisition_id = json_extract(NEW.result_json,'$.receipt.definition.input.acquisitionId')
                AND intake.request_sha256 = json_extract(NEW.result_json,'$.receipt.definition.requestSha256'))
            OR (NEW.result_kind = 'failed'
                AND json(intake.failure_json) = json(json_extract(NEW.result_json,'$.failure'))
                AND intake.source_id = json_extract(NEW.result_json,'$.definition.input.sourceId')
                AND intake.acquisition_id = json_extract(NEW.result_json,'$.definition.input.acquisitionId')
                AND intake.request_sha256 = json_extract(NEW.result_json,'$.definition.requestSha256'))
        )
)
BEGIN
    SELECT RAISE(ABORT, 'structure run input does not match its authorized intake');
END;

CREATE TRIGGER structure_run_input_insert_capture
BEFORE INSERT ON structure_run_inputs
WHEN NEW.result_kind IN ('frozen','observed') AND NOT EXISTS (
    SELECT 1 FROM data_sources AS source
    JOIN source_revisions AS revision ON revision.source_id = source.id
    WHERE source.case_id = NEW.case_id
        AND source.id = json_extract(NEW.result_json,'$.receipt.capture.source.sourceId')
        AND revision.revision = json_extract(NEW.result_json,'$.receipt.capture.source.revision')
        AND json_extract(revision.content_json,'$.acquisitionId')
            = json_extract(NEW.result_json,'$.receipt.capture.acquisitionId')
        AND (
            (NEW.result_kind = 'frozen'
                AND json_extract(revision.content_json,'$.logicalSize')
                    = json_extract(NEW.result_json,'$.receipt.logical.logicalSize')
                AND json_extract(revision.content_json,'$.logicalSha256')
                    = json_extract(NEW.result_json,'$.receipt.logical.logicalSha256')
                AND json_extract(revision.content_json,'$.logicalSha256Status') = 'verified'
                AND json_extract(revision.content_json,'$.metadataIdentity')
                    = json_extract(NEW.result_json,'$.receipt.physical.metadataIdentity'))
            OR (NEW.result_kind = 'observed'
                AND json(revision.content_json) = json(json_extract(NEW.result_json,'$.receipt.content'))
                AND json_type(NEW.result_json,'$.receipt.logical') IS NULL
                AND json_type(NEW.result_json,'$.receipt.physical') IS NULL
                AND json_extract(revision.content_json,'$.logicalSha256Status') = 'missing'
                AND json_extract(revision.content_json,'$.containerSha256Status') = 'missing'
                AND json_type(revision.content_json,'$.logicalSha256') IS 'null'
                AND json_type(revision.content_json,'$.containerSha256') IS 'null'))
)
BEGIN
    SELECT RAISE(ABORT, 'structure run input differs from its historical capture');
END;

CREATE TRIGGER structure_run_input_no_replace
BEFORE INSERT ON structure_run_inputs
WHEN EXISTS (
    SELECT 1 FROM structure_run_inputs
    WHERE (case_id = NEW.case_id AND run_id = NEW.run_id AND attempt_id = NEW.attempt_id
        AND (ticket_id = NEW.ticket_id OR work_key = NEW.work_key))
        OR (NEW.sequence > 0 AND sequence = NEW.sequence)
)
BEGIN
    SELECT RAISE(ABORT, 'structure run input identity is already recorded');
END;

CREATE TRIGGER structure_run_input_no_update
BEFORE UPDATE ON structure_run_inputs
BEGIN
    SELECT RAISE(ABORT, 'structure run input results are immutable');
END;

CREATE TRIGGER structure_run_input_no_delete
BEFORE DELETE ON structure_run_inputs
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN
    SELECT RAISE(ABORT, 'structure run input results cannot be deleted');
END;
