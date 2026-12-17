-- Retire derived Notebook IPC cursor state; preserve notes, citations, audit and investigation steps.
DROP TRIGGER notebook_case_created;
DROP TRIGGER notebook_entry_created;
DROP TRIGGER notebook_entry_updated;
DROP TRIGGER notebook_entry_deleted;
DROP TRIGGER notebook_step_created;
DROP TRIGGER notebook_step_updated;
DROP TRIGGER notebook_step_deleted;
DROP TABLE notebook_query_revisions;
