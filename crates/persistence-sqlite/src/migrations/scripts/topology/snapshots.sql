CREATE TABLE topology_snapshots (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    case_id TEXT NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    scope_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('pve','kubernetes','ceph')),
    name TEXT NOT NULL,
    members TEXT NOT NULL CHECK(json_valid(members) AND json_array_length(members)>0),
    relations TEXT NOT NULL CHECK(json_type(relations)='array' AND json_array_length(relations)>0),
    UNIQUE(case_id,scope_id,id)
);
CREATE INDEX topology_snapshot_page ON topology_snapshots(case_id,sequence);
CREATE TRIGGER topology_snapshot_immutable BEFORE UPDATE ON topology_snapshots
BEGIN SELECT RAISE(ABORT,'cluster snapshots are immutable'); END;
CREATE TABLE topology_snapshot_heads (
    case_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    snapshot_id TEXT NOT NULL,
    PRIMARY KEY(case_id,scope_id),
    FOREIGN KEY(case_id,scope_id,snapshot_id) REFERENCES topology_snapshots(case_id,scope_id,id) ON DELETE CASCADE
);
CREATE TABLE topology_judgments (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    case_id TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    snapshot_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    target_id TEXT NOT NULL,
    role TEXT NOT NULL,
    valid_from INTEGER,
    valid_until INTEGER,
    decision TEXT NOT NULL CHECK(decision IN ('confirm','reject','revoke','dismiss')),
    actor TEXT NOT NULL CHECK(length(trim(actor)) BETWEEN 1 AND 256),
    reason TEXT NOT NULL CHECK(length(trim(reason)) BETWEEN 1 AND 4096),
    previous_event INTEGER REFERENCES topology_judgments(sequence),
    recorded_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    CHECK(valid_from IS NULL OR valid_until IS NULL OR valid_from<valid_until),
    FOREIGN KEY(case_id,scope_id,snapshot_id) REFERENCES topology_snapshots(case_id,scope_id,id) ON DELETE CASCADE
);
CREATE INDEX topology_judgment_relation ON topology_judgments(case_id,scope_id,source_id,target_id,role,sequence);
CREATE TRIGGER topology_judgment_immutable BEFORE UPDATE ON topology_judgments
BEGIN SELECT RAISE(ABORT,'investigation judgments are immutable'); END;

CREATE VIEW topology_current_judgments AS
WITH latest AS (
    SELECT h.case_id,h.scope_id,h.snapshot_id AS current_id,j.source_id,j.target_id,j.role,
           coalesce(max(j.sequence) FILTER (WHERE j.snapshot_id=h.snapshot_id), max(j.sequence)) AS sequence
    FROM topology_snapshot_heads h JOIN topology_judgments j
        ON j.case_id=h.case_id AND j.scope_id=h.scope_id
    GROUP BY h.case_id,h.scope_id,h.snapshot_id,j.source_id,j.target_id,j.role
)
SELECT l.* FROM latest l JOIN topology_judgments j ON j.sequence=l.sequence
WHERE j.snapshot_id=l.current_id OR j.decision NOT IN ('revoke','dismiss');

CREATE TRIGGER topology_judgment_binding BEFORE INSERT ON topology_judgments
WHEN NOT EXISTS (
    SELECT 1 FROM topology_snapshot_heads
    WHERE case_id=NEW.case_id AND scope_id=NEW.scope_id AND snapshot_id=NEW.snapshot_id
) OR (NEW.decision='dismiss' AND NOT EXISTS (
    SELECT 1 FROM topology_judgments j WHERE j.sequence=NEW.previous_event
        AND j.snapshot_id<>NEW.snapshot_id
)) OR (NEW.decision<>'dismiss' AND NOT EXISTS (
    SELECT 1 FROM topology_snapshots s JOIN json_each(s.relations) edge
    WHERE s.id=NEW.snapshot_id
      AND json_extract(edge.value,'$.sourceId')=NEW.source_id
      AND json_extract(edge.value,'$.targetId')=NEW.target_id
      AND json_extract(edge.value,'$.role')=NEW.role
)) OR NEW.previous_event IS NOT coalesce(
    (SELECT sequence FROM topology_judgments
     WHERE case_id=NEW.case_id AND scope_id=NEW.scope_id AND source_id=NEW.source_id
       AND target_id=NEW.target_id AND role=NEW.role AND snapshot_id=NEW.snapshot_id
     ORDER BY sequence DESC LIMIT 1),
    (SELECT CASE WHEN decision NOT IN ('revoke','dismiss') THEN sequence END
     FROM topology_judgments WHERE case_id=NEW.case_id AND scope_id=NEW.scope_id
       AND source_id=NEW.source_id AND target_id=NEW.target_id AND role=NEW.role
     ORDER BY sequence DESC LIMIT 1)
)
BEGIN SELECT RAISE(ABORT,'cluster review context changed'); END;
CREATE TRIGGER topology_storage_retired AFTER DELETE ON storage_version_publications
WHEN NOT EXISTS (SELECT 1 FROM storage_version_publications WHERE version_id=OLD.version_id)
BEGIN
    DELETE FROM topology_snapshot_heads WHERE EXISTS (
        SELECT 1 FROM topology_snapshots s JOIN json_each(s.relations) e
        WHERE s.id=topology_snapshot_heads.snapshot_id
          AND json_extract(e.value,'$.storageVersion')=OLD.version_id
    );
END;
CREATE TRIGGER topology_member_removed AFTER DELETE ON linux_topology_memberships
BEGIN
    DELETE FROM topology_snapshot_heads WHERE scope_id=OLD.scope_id AND EXISTS (
        SELECT 1 FROM topology_snapshots s JOIN json_each(s.members) m
        WHERE s.id=topology_snapshot_heads.snapshot_id
          AND json_extract(m.value,'$.sourceId')=OLD.data_source_id
          AND json_extract(m.value,'$.role')=OLD.role
    );
END;
CREATE TRIGGER topology_source_revised AFTER INSERT ON source_revisions WHEN NEW.revision>1
BEGIN
    DELETE FROM topology_snapshot_heads WHERE case_id=NEW.case_id AND EXISTS (
        SELECT 1 FROM topology_snapshots s JOIN json_each(s.members) m
        WHERE s.id=topology_snapshot_heads.snapshot_id
          AND json_extract(m.value,'$.sourceId')=NEW.source_id
          AND json_extract(m.value,'$.revision')<>NEW.revision
    );
END;
