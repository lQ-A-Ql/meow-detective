DROP TRIGGER storage_object_version_retirement;
DROP TRIGGER ceph_rbd_object_retirement;
DROP TRIGGER ceph_fs_object_retirement;

CREATE TABLE source_revisions_new (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_json TEXT NOT NULL CHECK (json_valid(content_json)),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (source_id, revision),
    UNIQUE (case_id, source_id, revision)
);
INSERT INTO source_revisions_new
SELECT (SELECT case_id FROM data_sources WHERE id=r.source_id),
       r.source_id, r.revision, r.content_json, r.created_at
FROM source_revisions AS r;
DROP TABLE source_revisions;
ALTER TABLE source_revisions_new RENAME TO source_revisions;
CREATE TRIGGER source_revisions_immutable BEFORE UPDATE ON source_revisions
BEGIN SELECT RAISE(ABORT, 'source revisions are immutable'); END;
CREATE TRIGGER source_revisions_registration BEFORE INSERT ON source_revisions
WHEN NOT EXISTS (SELECT 1 FROM data_sources WHERE id=NEW.source_id AND case_id=NEW.case_id)
BEGIN SELECT RAISE(ABORT, 'source revision has no active registration'); END;
CREATE TRIGGER source_id_retired BEFORE INSERT ON data_sources
WHEN EXISTS (SELECT 1 FROM source_revisions WHERE source_id=NEW.id)
 AND NOT EXISTS (SELECT 1 FROM data_sources WHERE id=NEW.id)
BEGIN SELECT RAISE(ABORT, 'source identity is retired'); END;

-- Preserve sealed references without admitting unverified mappings for execution.
CREATE TABLE storage_version_history AS
SELECT o.case_id, v.* FROM storage_object_versions v JOIN storage_objects o ON o.id=v.storage_object_id;
CREATE UNIQUE INDEX idx_storage_history_id ON storage_version_history(case_id,id);
CREATE TRIGGER storage_version_history_immutable BEFORE UPDATE ON storage_version_history
BEGIN SELECT RAISE(ABORT, 'storage history is immutable'); END;
CREATE TABLE storage_input_history AS
SELECT s.case_id, i.*, 'HISTORY_ONLY' AS state, 'RANGE_UNKNOWN' AS reason
FROM structure_view_inputs i JOIN data_sources s ON s.id=i.derived_source_id;
CREATE UNIQUE INDEX idx_storage_input_history ON storage_input_history(case_id,derived_source_id,parent_source_id);
CREATE TRIGGER storage_input_history_immutable BEFORE UPDATE ON storage_input_history
BEGIN SELECT RAISE(ABORT, 'storage input history is immutable'); END;

DROP TABLE storage_object_versions;
CREATE TABLE storage_object_versions (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    storage_object_id TEXT NOT NULL REFERENCES storage_objects(id) ON DELETE NO ACTION,
    native_object_id_json TEXT NOT NULL CHECK (json_valid(native_object_id_json)),
    adapter_version TEXT NOT NULL,
    policy_version TEXT NOT NULL,
    mapping_digest TEXT NOT NULL CHECK (length(mapping_digest)=64 AND mapping_digest NOT GLOB '*[^0-9a-f]*'),
    acquisition_ids_json TEXT NOT NULL CHECK (json_valid(acquisition_ids_json)),
    parent_source_revisions_json TEXT NOT NULL CHECK (json_valid(parent_source_revisions_json)),
    native_versions_json TEXT NOT NULL CHECK (json_valid(native_versions_json)),
    consistency TEXT NOT NULL CHECK (consistency IN ('coherent','historical','partial','conflicted','indeterminate')),
    version_kind TEXT NOT NULL CHECK (version_kind IN ('derived_output','native_observation')),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX idx_storage_object_versions_object ON storage_object_versions(storage_object_id,created_at);
CREATE TRIGGER storage_object_versions_immutable BEFORE UPDATE ON storage_object_versions
BEGIN SELECT RAISE(ABORT, 'storage object versions are immutable'); END;

CREATE TABLE storage_version_publications (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    version_id TEXT NOT NULL REFERENCES storage_object_versions(id) ON DELETE NO ACTION,
    source_id TEXT NOT NULL REFERENCES data_sources(id) ON DELETE CASCADE,
    UNIQUE(version_id,source_id)
);
CREATE INDEX idx_storage_publications_source ON storage_version_publications(source_id,sequence);
CREATE TRIGGER storage_publications_immutable BEFORE UPDATE ON storage_version_publications
BEGIN SELECT RAISE(ABORT, 'storage publications are immutable'); END;
CREATE TRIGGER storage_publications_case BEFORE INSERT ON storage_version_publications
WHEN NOT EXISTS (
    SELECT 1 FROM storage_object_versions v JOIN storage_objects o ON o.id=v.storage_object_id
    JOIN data_sources s ON s.case_id=o.case_id
    WHERE v.id=NEW.version_id AND s.id=NEW.source_id
)
BEGIN SELECT RAISE(ABORT, 'storage publication case mismatch'); END;

CREATE TABLE structure_view_attempts_new (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    derived_source_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    input_fingerprint TEXT NOT NULL CHECK (length(input_fingerprint)=64 AND input_fingerprint NOT GLOB '*[^0-9a-f]*'),
    owner_id TEXT NOT NULL,
    generation TEXT NOT NULL,
    receipt TEXT NOT NULL CHECK (length(receipt)=64 AND receipt NOT GLOB '*[^0-9a-f]*'),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (derived_source_id,attempt_id)
);
INSERT INTO structure_view_attempts_new
SELECT (SELECT case_id FROM data_sources WHERE id=a.derived_source_id), a.*
FROM structure_view_attempts a;
DROP TABLE structure_view_attempts;
ALTER TABLE structure_view_attempts_new RENAME TO structure_view_attempts;
CREATE INDEX idx_structure_view_attempts_current ON structure_view_attempts(derived_source_id,created_at);
CREATE TRIGGER structure_view_attempts_immutable BEFORE UPDATE ON structure_view_attempts
BEGIN SELECT RAISE(ABORT, 'structure view attempts are immutable'); END;
