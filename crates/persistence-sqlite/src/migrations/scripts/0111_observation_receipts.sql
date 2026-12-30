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
CREATE TABLE archived_observation_details (
    observation_id TEXT PRIMARY KEY NOT NULL REFERENCES structure_observations(id) ON DELETE CASCADE,
    payload BLOB NOT NULL
);
CREATE TRIGGER archived_observation_details_immutable BEFORE UPDATE ON archived_observation_details
BEGIN SELECT RAISE(ABORT, 'archived observations are immutable'); END;
INSERT INTO structure_observation_receipts(observation_id,attempt_id,generation,receipt,state)
SELECT id,attempt_id,generation,receipt,state FROM structure_observations;

DROP TRIGGER lineage_receipt_insert_binding;
DROP TRIGGER structure_observations_immutable;
DROP INDEX idx_structure_observations_attempt;
ALTER TABLE structure_observations DROP COLUMN attempt_id;
ALTER TABLE structure_observations DROP COLUMN generation;
ALTER TABLE structure_observations DROP COLUMN receipt;
CREATE TRIGGER structure_observations_immutable
BEFORE UPDATE OF id,case_id,source_id,source_revision,native_identity,native_version_json,
    location_kind,byte_offset,byte_length,gap_reason,parser_version,native_checksum_verified,
    detail_key,detail_blake3,created_at ON structure_observations
BEGIN SELECT RAISE(ABORT, 'structure observations are immutable'); END;

CREATE TRIGGER observation_receipts_immutable BEFORE UPDATE ON structure_observation_receipts
WHEN NEW.sequence<>OLD.sequence OR NEW.observation_id<>OLD.observation_id
    OR NEW.attempt_id<>OLD.attempt_id OR NEW.generation<>OLD.generation
    OR NEW.receipt<>OLD.receipt OR OLD.state<>'pending' OR NEW.state<>'published'
BEGIN SELECT RAISE(ABORT, 'invalid observation publication transition'); END;
CREATE VIEW published_observation_receipts AS
SELECT o.case_id,o.source_id,o.source_revision,o.id,r.attempt_id,r.generation,r.receipt
FROM structure_observations o JOIN structure_observation_receipts r ON r.observation_id=o.id
WHERE o.state='published' AND r.state='published';

CREATE TRIGGER lineage_receipt_insert_binding BEFORE INSERT ON lineage_generation_receipts
WHEN NOT EXISTS (
    SELECT 1 FROM data_sources AS source JOIN source_revisions AS revision ON revision.source_id=source.id
    WHERE source.id=NEW.source_id AND source.case_id=NEW.case_id AND revision.revision=NEW.source_revision
        AND revision.revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=source.id)
) OR (
    NEW.receipt_kind IN ('read_verification','snapshot_analysis') AND NOT EXISTS (
        SELECT 1 FROM structure_receipt_bodies AS receipt
        WHERE receipt.case_id=NEW.case_id AND receipt.receipt_id=NEW.receipt_id
            AND receipt.source_id=NEW.source_id AND receipt.source_revision=NEW.source_revision
            AND json_extract(receipt.receipt_json,'$.receipt.generationIdentity')=NEW.generation
            AND ((NEW.receipt_kind='read_verification' AND receipt.receipt_kind='range')
                OR (NEW.receipt_kind='snapshot_analysis' AND receipt.receipt_kind='snapshot'))
    )
) OR (
    NEW.receipt_kind='observation_publication' AND NOT EXISTS (
        SELECT 1 FROM published_observation_receipts WHERE case_id=NEW.case_id AND source_id=NEW.source_id
            AND source_revision=NEW.source_revision AND generation=NEW.generation AND receipt=NEW.receipt_id
    )
) OR (
    NEW.receipt_kind='source_publication' AND NOT EXISTS (
        SELECT 1 FROM structure_view_attempts AS attempt
        JOIN data_source_catalog_publications AS publication ON publication.data_source_id=attempt.derived_source_id
            AND publication.attempt_id=attempt.attempt_id AND publication.input_fingerprint=attempt.input_fingerprint
        WHERE attempt.case_id=NEW.case_id AND attempt.derived_source_id=NEW.source_id
            AND attempt.generation=NEW.generation AND attempt.receipt=NEW.receipt_id
            AND publication.catalog_digest=NEW.receipt_id AND publication.state='published'
    )
)
BEGIN SELECT RAISE(ABORT, 'lineage receipt publication binding is invalid'); END;
