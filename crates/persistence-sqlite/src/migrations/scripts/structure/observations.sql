CREATE TABLE structure_observations (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    source_revision INTEGER NOT NULL,
    native_identity TEXT NOT NULL,
    native_version_json TEXT NOT NULL CHECK (json_valid(native_version_json)),
    location_kind TEXT NOT NULL CHECK (location_kind IN ('source_window', 'unavailable')),
    byte_offset INTEGER,
    byte_length INTEGER,
    gap_reason TEXT,
    parser_version TEXT NOT NULL,
    native_checksum_verified INTEGER NOT NULL CHECK (native_checksum_verified IN (0, 1)),
    detail_key TEXT NOT NULL,
    detail_blake3 TEXT NOT NULL CHECK (length(detail_blake3)=64 AND detail_blake3 NOT GLOB '*[^0-9a-f]*'),
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','published')),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    FOREIGN KEY (case_id,source_id,source_revision) REFERENCES source_revisions(case_id,source_id,revision),
    CHECK (
        (location_kind='source_window' AND byte_offset IS NOT NULL AND byte_offset>=0
            AND byte_length IS NOT NULL AND byte_length>0 AND gap_reason IS NULL)
        OR (location_kind='unavailable' AND byte_offset IS NULL AND byte_length IS NULL AND gap_reason IS NOT NULL)
    )
);
CREATE INDEX idx_structure_observations_revision ON structure_observations(source_id,source_revision,state);
CREATE TRIGGER structure_observations_immutable
BEFORE UPDATE OF id,case_id,source_id,source_revision,native_identity,native_version_json,
    location_kind,byte_offset,byte_length,gap_reason,parser_version,native_checksum_verified,
    detail_key,detail_blake3,created_at ON structure_observations
BEGIN SELECT RAISE(ABORT,'structure observations are immutable'); END;
CREATE TRIGGER structure_observations_publication_transition BEFORE UPDATE OF state ON structure_observations
WHEN OLD.state<>'pending' OR NEW.state<>'published'
BEGIN SELECT RAISE(ABORT,'invalid observation publication transition'); END;

CREATE TABLE structure_observation_receipts (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    observation_id TEXT NOT NULL REFERENCES structure_observations(id) ON DELETE CASCADE,
    attempt_id TEXT NOT NULL CHECK (length(attempt_id)>0),
    generation TEXT NOT NULL CHECK (length(generation)>0),
    receipt TEXT NOT NULL CHECK (length(receipt)=64 AND receipt NOT GLOB '*[^0-9a-f]*'),
    state TEXT NOT NULL CHECK (state IN ('pending','published')),
    UNIQUE (observation_id,attempt_id)
);
CREATE INDEX idx_observation_receipts_publication
ON structure_observation_receipts(observation_id,state,sequence);
CREATE INDEX idx_observation_receipts_generation
ON structure_observation_receipts(generation,receipt,state);
CREATE TRIGGER observation_receipts_immutable BEFORE UPDATE ON structure_observation_receipts
WHEN NEW.sequence<>OLD.sequence OR NEW.observation_id<>OLD.observation_id
    OR NEW.attempt_id<>OLD.attempt_id OR NEW.generation<>OLD.generation
    OR NEW.receipt<>OLD.receipt OR OLD.state<>'pending' OR NEW.state<>'published'
BEGIN SELECT RAISE(ABORT,'invalid observation publication transition'); END;
CREATE VIEW published_observation_receipts AS
SELECT o.case_id,o.source_id,o.source_revision,o.id,r.attempt_id,r.generation,r.receipt
FROM structure_observations o JOIN structure_observation_receipts r ON r.observation_id=o.id
WHERE o.state='published' AND r.state='published';

CREATE TABLE archived_observation_details (
    observation_id TEXT PRIMARY KEY NOT NULL REFERENCES structure_observations(id) ON DELETE CASCADE,
    payload BLOB NOT NULL
);
CREATE TRIGGER archived_observation_details_immutable BEFORE UPDATE ON archived_observation_details
BEGIN SELECT RAISE(ABORT,'archived observations are immutable'); END;
