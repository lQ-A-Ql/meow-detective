CREATE TABLE storage_member_facts (
    id TEXT PRIMARY KEY NOT NULL,
    case_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    kind TEXT NOT NULL,
    native_id TEXT NOT NULL,
    member_json TEXT NOT NULL CHECK(json_valid(member_json)),
    FOREIGN KEY(case_id,source_id,revision) REFERENCES source_revisions(case_id,source_id,revision) ON DELETE CASCADE
);
CREATE INDEX storage_member_source ON storage_member_facts(case_id,source_id,revision);
CREATE VIEW storage_invalid_views AS
WITH RECURSIVE invalid(case_id,source_id) AS (
    SELECT i.case_id,i.derived_source_id FROM structure_view_inputs i
    WHERE i.parent_revision IS NOT (
        SELECT MAX(r.revision) FROM data_sources s JOIN source_revisions r
          ON r.source_id=s.id AND r.case_id=s.case_id
        WHERE s.case_id=i.case_id AND s.id=i.parent_source_id
    )
    UNION
    SELECT i.case_id,i.derived_source_id FROM structure_view_inputs i JOIN invalid v
      ON v.case_id=i.case_id AND v.source_id=i.parent_source_id
)
SELECT case_id,source_id FROM invalid;
CREATE TRIGGER storage_member_immutable BEFORE UPDATE ON storage_member_facts
BEGIN SELECT RAISE(ABORT,'storage member is immutable'); END;
CREATE TABLE storage_run_members (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt_id TEXT NOT NULL,
    member_id TEXT NOT NULL REFERENCES storage_member_facts(id) ON DELETE CASCADE,
    receipt_id TEXT NOT NULL,
    PRIMARY KEY(case_id,run_id,attempt_id,member_id,receipt_id),
    FOREIGN KEY(case_id,run_id) REFERENCES structure_runs(case_id,run_id) ON DELETE CASCADE
);
CREATE TABLE storage_inventory (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    object_id TEXT NOT NULL,
    version_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('candidate','conflict','missing','planned','published')),
    published_version TEXT GENERATED ALWAYS AS (
        CASE WHEN state='published' THEN version_id END
    ) VIRTUAL REFERENCES storage_object_versions(id),
    proposal_json TEXT CHECK(proposal_json IS NULL OR json_valid(proposal_json)),
    missing_devices TEXT NOT NULL CHECK(json_type(missing_devices)='array'),
    protection TEXT NOT NULL CHECK(json_type(protection)='array'),
    CHECK((state='planned')=(proposal_json IS NOT NULL)),
    UNIQUE(case_id,version_id)
);
CREATE INDEX storage_inventory_object ON storage_inventory(case_id,object_id,sequence);
CREATE INDEX storage_inventory_page ON storage_inventory(case_id,sequence);
CREATE TABLE storage_inventory_members (
    inventory_id INTEGER NOT NULL REFERENCES storage_inventory(sequence) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    member_id TEXT NOT NULL REFERENCES storage_member_facts(id) ON DELETE NO ACTION,
    PRIMARY KEY(inventory_id,ordinal),
    UNIQUE(inventory_id,member_id)
);
CREATE INDEX storage_inventory_reverse ON storage_inventory_members(member_id,inventory_id);
CREATE TABLE storage_inventory_evidence (
    inventory_id INTEGER NOT NULL REFERENCES storage_inventory(sequence) ON DELETE CASCADE,
    receipt_id TEXT NOT NULL,
    PRIMARY KEY(inventory_id,receipt_id)
);
CREATE TRIGGER storage_inventory_immutable BEFORE UPDATE ON storage_inventory
BEGIN SELECT RAISE(ABORT,'storage inventory is immutable'); END;
CREATE TRIGGER storage_inventory_members_immutable BEFORE UPDATE ON storage_inventory_members
BEGIN SELECT RAISE(ABORT,'storage inputs are immutable'); END;
