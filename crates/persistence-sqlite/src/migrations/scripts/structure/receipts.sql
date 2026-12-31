-- Native bodies retain their original source and execution identities.
CREATE TABLE structure_receipt_bodies (
    case_id TEXT NOT NULL CHECK (length(trim(case_id)) BETWEEN 1 AND 512),
    attempt_id TEXT NOT NULL CHECK (length(trim(attempt_id)) BETWEEN 1 AND 512),
    owner_id TEXT NOT NULL CHECK (length(trim(owner_id)) BETWEEN 1 AND 512),
    source_id TEXT NOT NULL CHECK (length(trim(source_id)) BETWEEN 1 AND 512),
    source_revision INTEGER NOT NULL CHECK (
        typeof(source_revision) = 'integer' AND source_revision > 0
    ),
    receipt_id TEXT NOT NULL CHECK (length(trim(receipt_id)) BETWEEN 1 AND 512),
    receipt_kind TEXT NOT NULL CHECK (receipt_kind IN ('range', 'snapshot')),
    receipt_json TEXT NOT NULL CHECK (
        length(CAST(receipt_json AS BLOB)) BETWEEN 2 AND 262144
        AND json_valid(receipt_json) AND json_type(receipt_json) = 'object'
        AND json_type(receipt_json, '$.receipt') = 'object'
        AND COALESCE(json_extract(receipt_json, '$.kind') = receipt_kind, 0)
        AND COALESCE(json_extract(receipt_json, '$.receipt.id') = receipt_id, 0)
        AND COALESCE(json_extract(receipt_json, '$.receipt.sourceRevision.caseId') = case_id, 0)
        AND COALESCE(json_extract(receipt_json, '$.receipt.sourceRevision.sourceId') = source_id, 0)
        AND COALESCE(
            typeof(json_extract(receipt_json, '$.receipt.sourceRevision.revision')) = 'integer'
            AND json_extract(receipt_json, '$.receipt.sourceRevision.revision') = source_revision,
            0
        )
        AND COALESCE(json_extract(receipt_json, '$.receipt.attempt.attemptId') = attempt_id, 0)
        AND COALESCE(json_extract(receipt_json, '$.receipt.attempt.owner') = owner_id, 0)
    ),
    PRIMARY KEY (case_id, receipt_id)
) WITHOUT ROWID;

CREATE TRIGGER structure_receipt_insert_binding
BEFORE INSERT ON structure_receipt_bodies
WHEN NOT EXISTS (
    SELECT 1 FROM cases AS owning_case
    JOIN data_sources AS source ON source.case_id = owning_case.id
    JOIN source_revisions AS revision ON revision.source_id = source.id
    WHERE owning_case.id = NEW.case_id AND source.id = NEW.source_id
        AND revision.revision = NEW.source_revision
        AND revision.revision = (
            SELECT MAX(current.revision) FROM source_revisions AS current
            WHERE current.source_id = NEW.source_id
        )
)
BEGIN
    SELECT RAISE(ABORT, 'structure receipt source binding is invalid');
END;

CREATE TRIGGER structure_receipt_insert_dependencies
BEFORE INSERT ON structure_receipt_bodies
WHEN json_type(NEW.receipt_json, '$.receipt.dependencyRevisions') IS NOT 'array'
    OR NOT EXISTS (
        SELECT 1 FROM json_each(NEW.receipt_json, '$.receipt.dependencyRevisions') AS dependency
        WHERE json_extract(dependency.value, '$.caseId') = NEW.case_id
            AND json_extract(dependency.value, '$.sourceId') = NEW.source_id
            AND json_extract(dependency.value, '$.revision') = NEW.source_revision
    )
    OR EXISTS (
        SELECT 1 FROM json_each(NEW.receipt_json, '$.receipt.dependencyRevisions') AS dependency
        WHERE dependency.type <> 'object'
            OR NOT EXISTS (
                SELECT 1 FROM data_sources AS source
                JOIN source_revisions AS revision ON revision.source_id = source.id
                WHERE source.case_id = NEW.case_id
                    AND json_extract(dependency.value, '$.caseId') = NEW.case_id
                    AND json_extract(dependency.value, '$.sourceId') = source.id
                    AND typeof(json_extract(dependency.value, '$.revision')) = 'integer'
                    AND json_extract(dependency.value, '$.revision') = revision.revision
                    AND revision.revision = (
                        SELECT MAX(current.revision) FROM source_revisions AS current
                        WHERE current.source_id = source.id
                    )
            )
    )
    OR (
        SELECT COUNT(*) <> COUNT(DISTINCT json_extract(dependency.value, '$.sourceId'))
        FROM json_each(NEW.receipt_json, '$.receipt.dependencyRevisions') AS dependency
    )
BEGIN
    SELECT RAISE(ABORT, 'structure receipt dependency revisions are invalid');
END;

CREATE TRIGGER structure_receipt_no_replace
BEFORE INSERT ON structure_receipt_bodies
WHEN EXISTS (
    SELECT 1 FROM structure_receipt_bodies
    WHERE case_id = NEW.case_id AND receipt_id = NEW.receipt_id
)
BEGIN
    SELECT RAISE(ABORT, 'structure receipt identity is already recorded');
END;

CREATE TRIGGER structure_receipt_no_update
BEFORE UPDATE ON structure_receipt_bodies
BEGIN
    SELECT RAISE(ABORT, 'structure receipts are immutable');
END;

CREATE TRIGGER structure_receipt_no_delete
BEFORE DELETE ON structure_receipt_bodies
BEGIN
    SELECT RAISE(ABORT, 'structure receipts cannot be deleted');
END;

-- Historical uses remain after live case, source and run registration is removed.
CREATE TABLE structure_receipt_runs (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT CHECK (sequence > 0),
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL CHECK (length(trim(run_id)) BETWEEN 1 AND 512),
    attempt_id TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    source_revision INTEGER NOT NULL CHECK (
        typeof(source_revision) = 'integer' AND source_revision > 0
    ),
    receipt_id TEXT NOT NULL,
    UNIQUE (case_id, run_id, attempt_id, owner_id, receipt_id),
    FOREIGN KEY (case_id, receipt_id)
        REFERENCES structure_receipt_bodies(case_id, receipt_id)
);

CREATE INDEX idx_structure_receipts_scope_page
    ON structure_receipt_runs(
        case_id, run_id, attempt_id, owner_id, source_id, source_revision, sequence
    );

CREATE INDEX idx_structure_receipt_runs_body
    ON structure_receipt_runs(case_id, receipt_id, sequence);

CREATE TRIGGER structure_receipt_run_insert_binding
BEFORE INSERT ON structure_receipt_runs
WHEN NOT EXISTS (
    SELECT 1 FROM structure_receipt_bodies AS body
    JOIN cases AS owning_case ON owning_case.id = body.case_id
    JOIN data_sources AS source ON source.case_id = body.case_id AND source.id = body.source_id
    JOIN source_revisions AS revision ON revision.source_id = source.id
    WHERE body.case_id = NEW.case_id AND body.receipt_id = NEW.receipt_id
        AND body.source_id = NEW.source_id AND body.source_revision = NEW.source_revision
        AND body.attempt_id = NEW.attempt_id AND body.owner_id = NEW.owner_id
        AND revision.revision = NEW.source_revision
        AND revision.revision = (
            SELECT MAX(current.revision) FROM source_revisions AS current
            WHERE current.source_id = NEW.source_id
        )
) OR NOT EXISTS (
    SELECT 1 FROM structure_runs AS run
    JOIN structure_run_attempts AS attempt ON attempt.case_id = run.case_id
        AND attempt.run_id = run.run_id AND attempt.attempt_id = run.current_attempt_id
    WHERE run.case_id = NEW.case_id AND run.run_id = NEW.run_id
        AND run.current_attempt_id = NEW.attempt_id AND run.owner_id = NEW.owner_id
        AND run.state = 'running' AND attempt.state = 'running'
        AND attempt.owner_id = NEW.owner_id
)
BEGIN
    SELECT RAISE(ABORT, 'structure receipt run binding is invalid');
END;

CREATE TRIGGER structure_receipt_run_insert_dependencies
BEFORE INSERT ON structure_receipt_runs
WHEN EXISTS (
    SELECT 1 FROM structure_receipt_bodies AS body,
        json_each(body.receipt_json, '$.receipt.dependencyRevisions') AS dependency
    WHERE body.case_id = NEW.case_id AND body.receipt_id = NEW.receipt_id
        AND NOT EXISTS (
            SELECT 1 FROM data_sources AS source
            JOIN source_revisions AS revision ON revision.source_id = source.id
            WHERE source.case_id = NEW.case_id
                AND json_extract(dependency.value, '$.caseId') = NEW.case_id
                AND json_extract(dependency.value, '$.sourceId') = source.id
                AND typeof(json_extract(dependency.value, '$.revision')) = 'integer'
                AND json_extract(dependency.value, '$.revision') = revision.revision
                AND revision.revision = (
                    SELECT MAX(current.revision) FROM source_revisions AS current
                    WHERE current.source_id = source.id
                )
        )
)
BEGIN
    SELECT RAISE(ABORT, 'structure receipt run dependencies are no longer current');
END;

CREATE TRIGGER structure_receipt_run_no_replace
BEFORE INSERT ON structure_receipt_runs
WHEN EXISTS (
    SELECT 1 FROM structure_receipt_runs
    WHERE (case_id = NEW.case_id AND run_id = NEW.run_id AND attempt_id = NEW.attempt_id
        AND owner_id = NEW.owner_id AND receipt_id = NEW.receipt_id)
        OR (NEW.sequence > 0 AND sequence = NEW.sequence)
)
BEGIN
    SELECT RAISE(ABORT, 'structure receipt run is already recorded');
END;

CREATE TRIGGER structure_receipt_run_no_update
BEFORE UPDATE ON structure_receipt_runs
BEGIN
    SELECT RAISE(ABORT, 'structure receipt runs are immutable');
END;

CREATE TRIGGER structure_receipt_run_no_delete
BEFORE DELETE ON structure_receipt_runs
BEGIN
    SELECT RAISE(ABORT, 'structure receipt runs cannot be deleted');
END;

-- Each row represents one run's recorded use of a native body.
CREATE VIEW structure_receipts AS
SELECT usage.sequence, usage.case_id, usage.run_id, usage.attempt_id, usage.owner_id,
    usage.source_id, usage.source_revision, body.receipt_id, body.receipt_kind, body.receipt_json
FROM structure_receipt_runs AS usage
JOIN structure_receipt_bodies AS body
    ON body.case_id = usage.case_id AND body.receipt_id = usage.receipt_id;
