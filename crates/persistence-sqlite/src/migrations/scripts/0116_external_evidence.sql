CREATE TABLE external_evidence_sets (
    id TEXT NOT NULL,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    evidence_kind TEXT NOT NULL,
    collection_mode TEXT NOT NULL CHECK(collection_mode='offline_export'),
    tenant TEXT,
    account TEXT,
    subscription TEXT,
    project TEXT,
    region TEXT,
    zone TEXT,
    request_id TEXT,
    export_id TEXT,
    collector_id TEXT NOT NULL,
    collector_version TEXT NOT NULL,
    acquired_at TEXT NOT NULL,
    observed_from TEXT,
    observed_until TEXT,
    retention_until TEXT,
    original_timezone TEXT,
    manifest_blake3 TEXT NOT NULL CHECK(length(manifest_blake3)=64),
    manifest_json TEXT NOT NULL CHECK(json_valid(manifest_json)),
    state TEXT NOT NULL CHECK(state IN ('registered','partial','verified')),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY(case_id,id)
);
CREATE INDEX external_evidence_sets_case_created
ON external_evidence_sets(case_id,created_at,id);
CREATE TRIGGER external_evidence_sets_immutable BEFORE UPDATE ON external_evidence_sets
BEGIN SELECT RAISE(ABORT,'external evidence sets are immutable'); END;

CREATE TABLE external_evidence_members (
    case_id TEXT NOT NULL,
    set_id TEXT NOT NULL,
    ordinal INTEGER NOT NULL CHECK(ordinal>=0),
    locator TEXT NOT NULL,
    object_version TEXT,
    generation TEXT,
    size_bytes INTEGER NOT NULL CHECK(size_bytes>=0),
    sha256 TEXT CHECK(sha256 IS NULL OR length(sha256)=64),
    blake3 TEXT CHECK(blake3 IS NULL OR length(blake3)=64),
    PRIMARY KEY(case_id,set_id,ordinal),
    FOREIGN KEY(case_id,set_id) REFERENCES external_evidence_sets(case_id,id) ON DELETE CASCADE
);
CREATE INDEX external_evidence_members_locator
ON external_evidence_members(case_id,locator);
CREATE TRIGGER external_evidence_members_immutable BEFORE UPDATE ON external_evidence_members
BEGIN SELECT RAISE(ABORT,'external evidence members are immutable'); END;
