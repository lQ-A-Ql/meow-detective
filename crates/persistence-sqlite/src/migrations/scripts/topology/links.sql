CREATE TABLE analysis_object_links (
    analysis_object_id TEXT NOT NULL,
    analysis_kind TEXT NOT NULL CHECK (analysis_kind IN ('file_entry', 'artifact', 'timeline_event', 'finding', 'report')),
    environment_object_id TEXT REFERENCES environment_objects(id) ON DELETE CASCADE,
    storage_object_id TEXT REFERENCES storage_objects(id) ON DELETE CASCADE,
    evidence_source_id TEXT REFERENCES data_sources(id) ON DELETE CASCADE,
    relation_kind TEXT NOT NULL CHECK (relation_kind IN ('derived_from', 'observed_on', 'stored_in', 'supported_by')),
    PRIMARY KEY (analysis_object_id, analysis_kind, relation_kind, environment_object_id, storage_object_id, evidence_source_id)
);
