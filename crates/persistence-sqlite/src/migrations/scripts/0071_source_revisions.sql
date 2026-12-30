CREATE TABLE source_revisions (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_json TEXT NOT NULL CHECK (json_valid(content_json)),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (case_id, source_id, revision)
);
CREATE INDEX idx_source_revisions_source ON source_revisions(source_id, revision);
CREATE TRIGGER source_revisions_registration BEFORE INSERT ON source_revisions
WHEN NOT EXISTS (SELECT 1 FROM data_sources WHERE id=NEW.source_id AND case_id=NEW.case_id)
BEGIN SELECT RAISE(ABORT, 'source revision has no active registration'); END;
CREATE TRIGGER source_id_retired BEFORE INSERT ON data_sources
WHEN EXISTS (SELECT 1 FROM source_revisions WHERE source_id=NEW.id)
 AND NOT EXISTS (SELECT 1 FROM data_sources WHERE id=NEW.id)
BEGIN SELECT RAISE(ABORT, 'source identity is retired'); END;

CREATE TRIGGER source_revisions_immutable
BEFORE UPDATE ON source_revisions
BEGIN
    SELECT RAISE(ABORT, 'source revisions are immutable');
END;

CREATE TABLE structure_view_inputs (
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    derived_source_id TEXT NOT NULL,
    input_ordinal INTEGER NOT NULL CHECK (input_ordinal>=0),
    parent_source_id TEXT NOT NULL,
    parent_revision INTEGER NOT NULL,
    PRIMARY KEY (case_id, derived_source_id, input_ordinal),
    UNIQUE (derived_source_id, parent_source_id),
    FOREIGN KEY (case_id, parent_source_id, parent_revision)
        REFERENCES source_revisions(case_id, source_id, revision) DEFERRABLE INITIALLY DEFERRED,
    CHECK (derived_source_id <> parent_source_id)
);
CREATE INDEX idx_view_parent_revision ON structure_view_inputs(case_id, parent_source_id, parent_revision);

CREATE TRIGGER structure_view_inputs_immutable
BEFORE UPDATE ON structure_view_inputs
BEGIN
    SELECT RAISE(ABORT, 'structure view inputs are immutable');
END;
