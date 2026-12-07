ALTER TABLE evidence_citations RENAME COLUMN target_node_type TO target_kind;
ALTER TABLE evidence_citations RENAME COLUMN target_node_id TO target_json;
DROP INDEX idx_citations_target_type;
CREATE INDEX idx_citations_target ON evidence_citations(target_kind, target_json);

CREATE TABLE notebook_query_revisions (
    case_id TEXT PRIMARY KEY NOT NULL REFERENCES cases(id) ON DELETE CASCADE,
    entries_revision INTEGER NOT NULL DEFAULT 0 CHECK(entries_revision BETWEEN 0 AND 9223372036854775807),
    steps_revision INTEGER NOT NULL DEFAULT 0 CHECK(steps_revision BETWEEN 0 AND 9223372036854775807)
);
INSERT INTO notebook_query_revisions(case_id) SELECT id FROM cases;

CREATE TRIGGER notebook_case_created AFTER INSERT ON cases BEGIN
    INSERT INTO notebook_query_revisions(case_id) VALUES(NEW.id);
END;
CREATE TRIGGER notebook_entry_created AFTER INSERT ON notebook_entries BEGIN
    UPDATE notebook_query_revisions SET entries_revision=entries_revision+1 WHERE case_id=NEW.case_id;
END;
CREATE TRIGGER notebook_entry_updated AFTER UPDATE ON notebook_entries BEGIN
    UPDATE notebook_query_revisions SET entries_revision=entries_revision+1 WHERE case_id IN(OLD.case_id,NEW.case_id);
END;
CREATE TRIGGER notebook_entry_deleted AFTER DELETE ON notebook_entries BEGIN
    UPDATE notebook_query_revisions SET entries_revision=entries_revision+1 WHERE case_id=OLD.case_id;
END;
CREATE TRIGGER notebook_step_created AFTER INSERT ON investigation_steps BEGIN
    UPDATE notebook_query_revisions SET steps_revision=steps_revision+1 WHERE case_id=NEW.case_id;
END;
CREATE TRIGGER notebook_step_updated AFTER UPDATE ON investigation_steps BEGIN
    UPDATE notebook_query_revisions SET steps_revision=steps_revision+1 WHERE case_id IN(OLD.case_id,NEW.case_id);
END;
CREATE TRIGGER notebook_step_deleted AFTER DELETE ON investigation_steps BEGIN
    UPDATE notebook_query_revisions SET steps_revision=steps_revision+1 WHERE case_id=OLD.case_id;
END;

CREATE INDEX idx_notebook_case_page ON notebook_entries(case_id, created_at DESC, id DESC);
CREATE INDEX idx_steps_case_page ON investigation_steps(case_id, timestamp DESC, id DESC);
