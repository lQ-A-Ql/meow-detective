CREATE TABLE structure_run_attempt_selections (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    target_ids_json TEXT NOT NULL CHECK (
        length(CAST(target_ids_json AS BLOB)) BETWEEN 2 AND 262144
        AND json_valid(target_ids_json) AND json_type(target_ids_json)='array'
        AND json_array_length(target_ids_json) BETWEEN 1 AND 4096
    ),
    PRIMARY KEY (case_id,run_id,attempt_id),
    FOREIGN KEY (case_id,run_id,attempt_id,owner_id)
        REFERENCES structure_run_attempts(case_id,run_id,attempt_id,owner_id) ON DELETE CASCADE
);

CREATE TABLE structure_run_selection_members (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    member_kind TEXT NOT NULL CHECK (member_kind IN ('work','input')),
    member_id TEXT NOT NULL CHECK (length(trim(member_id)) BETWEEN 1 AND 1024),
    PRIMARY KEY (case_id,run_id,attempt_id,member_kind,member_id),
    FOREIGN KEY (case_id,run_id,attempt_id)
        REFERENCES structure_run_attempt_selections(case_id,run_id,attempt_id) ON DELETE CASCADE
);

CREATE TRIGGER structure_run_selection_owner
BEFORE INSERT ON structure_run_attempt_selections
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
    SELECT RAISE(ABORT, 'structure attempt selection lost its current owner');
END;

CREATE TRIGGER structure_run_selection_member_owner
BEFORE INSERT ON structure_run_selection_members
WHEN NOT EXISTS (
    SELECT 1 FROM structure_run_attempt_selections AS selection
    JOIN structure_runs AS run ON run.case_id=selection.case_id AND run.run_id=selection.run_id
        AND run.current_attempt_id=selection.attempt_id AND run.owner_id=selection.owner_id
    WHERE selection.case_id=NEW.case_id AND selection.run_id=NEW.run_id
        AND selection.attempt_id=NEW.attempt_id AND run.state IN ('queued','running')
)
BEGIN
    SELECT RAISE(ABORT, 'structure selection membership lost its current owner');
END;

CREATE TRIGGER structure_run_selection_no_update
BEFORE UPDATE ON structure_run_attempt_selections
BEGIN
    SELECT RAISE(ABORT, 'structure attempt target selection is immutable');
END;

CREATE TRIGGER structure_run_selection_no_delete
BEFORE DELETE ON structure_run_attempt_selections
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN
    SELECT RAISE(ABORT, 'structure attempt target selection cannot be deleted');
END;

CREATE TRIGGER structure_run_selection_no_replace
BEFORE INSERT ON structure_run_attempt_selections
WHEN EXISTS (
    SELECT 1 FROM structure_run_attempt_selections
    WHERE case_id=NEW.case_id AND run_id=NEW.run_id AND attempt_id=NEW.attempt_id
)
BEGIN
    SELECT RAISE(ABORT, 'structure attempt target selection is already recorded');
END;

CREATE TRIGGER structure_run_selection_member_no_update
BEFORE UPDATE ON structure_run_selection_members
BEGIN
    SELECT RAISE(ABORT, 'structure selection membership is immutable');
END;

CREATE TRIGGER structure_run_selection_member_no_delete
BEFORE DELETE ON structure_run_selection_members
WHEN EXISTS (SELECT 1 FROM cases WHERE id=OLD.case_id)
BEGIN
    SELECT RAISE(ABORT, 'structure selection membership cannot be deleted');
END;

CREATE TRIGGER structure_run_selection_member_no_replace
BEFORE INSERT ON structure_run_selection_members
WHEN EXISTS (
    SELECT 1 FROM structure_run_selection_members
    WHERE case_id=NEW.case_id AND run_id=NEW.run_id AND attempt_id=NEW.attempt_id
        AND member_kind=NEW.member_kind AND member_id=NEW.member_id
)
BEGIN
    SELECT RAISE(ABORT, 'structure selection membership is already recorded');
END;
