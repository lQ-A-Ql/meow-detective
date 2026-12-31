CREATE TABLE structure_intakes (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    ticket_id TEXT NOT NULL CHECK (length(trim(ticket_id)) > 0),
    source_id TEXT NOT NULL CHECK (length(trim(source_id)) > 0),
    acquisition_id TEXT NOT NULL CHECK (length(trim(acquisition_id)) > 0),
    request_sha256 TEXT NOT NULL CHECK (
        length(request_sha256) = 64 AND request_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    locator_json TEXT NOT NULL CHECK (
        json_valid(locator_json) AND json_type(locator_json) = 'object'
        AND length(locator_json) BETWEEN 2 AND 65536
    ),
    state TEXT NOT NULL CHECK (state IN ('pending', 'frozen', 'observed', 'failed')),
    owner_id TEXT CHECK (owner_id IS NULL OR length(trim(owner_id)) > 0),
    capture_json TEXT CHECK (capture_json IS NULL OR json_valid(capture_json)),
    failure_json TEXT CHECK (failure_json IS NULL OR json_valid(failure_json)),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, ticket_id),
    UNIQUE (source_id),
    CHECK (
        (state = 'pending' AND capture_json IS NULL AND failure_json IS NULL)
        OR (state IN ('frozen', 'observed') AND owner_id IS NOT NULL AND capture_json IS NOT NULL AND failure_json IS NULL)
        OR (state = 'failed' AND owner_id IS NOT NULL AND capture_json IS NULL AND failure_json IS NOT NULL)
    )
);

CREATE INDEX idx_structure_intakes_request
ON structure_intakes(case_id, request_sha256, ticket_id);

CREATE TRIGGER structure_intake_identity_immutable
BEFORE UPDATE ON structure_intakes
WHEN NEW.case_id IS NOT OLD.case_id
    OR NEW.ticket_id IS NOT OLD.ticket_id
    OR NEW.source_id IS NOT OLD.source_id
    OR NEW.acquisition_id IS NOT OLD.acquisition_id
    OR NEW.request_sha256 IS NOT OLD.request_sha256
    OR NEW.locator_json IS NOT OLD.locator_json
BEGIN
    SELECT RAISE(ABORT, 'structure intake authorization is immutable');
END;

CREATE TRIGGER structure_intake_terminal_immutable
BEFORE UPDATE ON structure_intakes
WHEN OLD.state <> 'pending'
    AND (
        NEW.state IS NOT OLD.state OR NEW.owner_id IS NOT OLD.owner_id
        OR NEW.capture_json IS NOT OLD.capture_json OR NEW.failure_json IS NOT OLD.failure_json
    )
BEGIN
    SELECT RAISE(ABORT, 'structure intake result is immutable');
END;
