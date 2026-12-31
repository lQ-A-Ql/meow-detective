CREATE TABLE storage_object_versions (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    storage_object_id TEXT NOT NULL REFERENCES storage_objects(id),
    native_object_id_json TEXT NOT NULL CHECK (json_valid(native_object_id_json)),
    adapter_version TEXT NOT NULL,
    policy_version TEXT NOT NULL,
    mapping_digest TEXT NOT NULL CHECK (length(mapping_digest)=64 AND mapping_digest NOT GLOB '*[^0-9a-f]*'),
    acquisition_ids_json TEXT NOT NULL CHECK (json_valid(acquisition_ids_json)),
    parent_source_revisions_json TEXT NOT NULL CHECK (json_valid(parent_source_revisions_json)),
    single_parent TEXT GENERATED ALWAYS AS (
        CASE WHEN json_array_length(parent_source_revisions_json)=1 THEN parent_source_revisions_json END
    ) VIRTUAL,
    native_versions_json TEXT NOT NULL CHECK (json_valid(native_versions_json)),
    consistency TEXT NOT NULL CHECK (consistency IN ('coherent','historical','partial','conflicted','indeterminate')),
    version_kind TEXT NOT NULL CHECK (version_kind IN ('derived_output','native_observation')),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX idx_storage_object_versions_object ON storage_object_versions(storage_object_id,created_at);
CREATE INDEX idx_storage_version_mapping ON storage_object_versions(
    storage_object_id,version_kind,adapter_version,policy_version,single_parent
);
CREATE TRIGGER storage_object_versions_immutable BEFORE UPDATE ON storage_object_versions
BEGIN SELECT RAISE(ABORT, 'storage object versions are immutable'); END;

-- A native identifier can recur on different acquisitions. A mapping conflict
-- requires two interpretations of the same fixed inputs under the same policy.
CREATE VIEW storage_mapping_conflicts AS
SELECT v.id FROM storage_object_versions v
WHERE v.consistency='conflicted' OR EXISTS (
    SELECT 1 FROM storage_object_versions other
    WHERE other.storage_object_id=v.storage_object_id
      AND other.version_kind=v.version_kind
      AND other.adapter_version=v.adapter_version
      AND other.policy_version=v.policy_version
      AND other.single_parent IS v.single_parent
      AND other.native_versions_json=v.native_versions_json
      AND other.mapping_digest<>v.mapping_digest
      AND json_array_length(other.parent_source_revisions_json)=json_array_length(v.parent_source_revisions_json)
      AND (v.single_parent IS NOT NULL OR NOT EXISTS (
          SELECT value FROM json_each(v.parent_source_revisions_json)
          EXCEPT SELECT value FROM json_each(other.parent_source_revisions_json)
      ))
);

CREATE TABLE storage_version_publications (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    version_id TEXT NOT NULL REFERENCES storage_object_versions(id),
    source_id TEXT NOT NULL REFERENCES data_sources(id) ON DELETE CASCADE,
    UNIQUE(version_id,source_id)
);
CREATE INDEX idx_storage_publications_source ON storage_version_publications(source_id,sequence);
CREATE TRIGGER storage_publications_immutable BEFORE UPDATE ON storage_version_publications
BEGIN SELECT RAISE(ABORT, 'storage publications are immutable'); END;
CREATE TRIGGER storage_publications_case BEFORE INSERT ON storage_version_publications
WHEN NOT EXISTS (
    SELECT 1 FROM storage_object_versions v JOIN storage_objects o ON o.id=v.storage_object_id AND o.case_id=v.case_id
    JOIN data_sources s ON s.case_id=o.case_id
    WHERE v.id=NEW.version_id AND s.id=NEW.source_id
)
BEGIN SELECT RAISE(ABORT, 'storage publication case mismatch'); END;
