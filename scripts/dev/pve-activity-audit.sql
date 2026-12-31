-- sqlite3 -readonly -batch -csv -header <case>/app.db ".read scripts/dev/pve-activity-audit.sql"
-- One row per run, attempt, stage, operation and adapter. Ledger offsets measure
-- publication relative to job start. They do not measure activity execution time.
PRAGMA query_only = ON;
PRAGMA temp_store = MEMORY;

WITH activity AS (
    SELECT l.case_id, l.run_id, l.attempt_id, l.work_key,
           j.kind AS job_kind, j.started_at, j.finished_at,
           json_extract(d.definition_json, '$.stage') AS stage,
           json_extract(d.definition_json, '$.work.operationId') AS operation,
           json_extract(d.definition_json, '$.work.adapterId') AS adapter,
           a.state, length(CAST(d.definition_json AS BLOB)) AS definition_bytes
    FROM structure_run_activity_links l
    JOIN structure_runs r USING (case_id, run_id)
    JOIN jobs j ON j.case_id = r.case_id AND j.id = r.job_id
    JOIN structure_activities a
      ON a.case_id = l.case_id AND a.run_id = l.activity_run_id
     AND a.attempt_id = l.attempt_id AND a.work_key = l.work_key
    JOIN structure_run_activity_definitions d
      ON d.case_id = l.case_id AND d.run_id = l.run_id AND d.work_key = l.work_key
     AND d.definition_blake3 = a.definition_blake3
), links AS (
    SELECT e.case_id, e.run_id, e.attempt_id, e.work_key, count(*) AS link_count,
           min(unixepoch(f.created_at)) AS first_link, max(unixepoch(f.created_at)) AS last_link
    FROM execution_evidence_links e
    JOIN forensic_ledger f ON f.case_id = e.case_id AND f.sequence = e.ledger_sequence
    GROUP BY e.case_id, e.run_id, e.attempt_id, e.work_key
), projection AS (
    SELECT c.case_id, c.run_id, c.attempt_id, c.work_key,
           sum(p.completed_items) AS canonical_items, sum(ar.fact_count) AS archive_facts
    FROM structure_run_activity_checkpoints c
    JOIN lineage_projection_intents p
      ON p.case_id = c.case_id AND p.intent_id = json_extract(c.checkpoint_json, '$.intentId')
     AND p.projection = 'native-execution-facts-v1'
    LEFT JOIN lineage_archives ar ON ar.case_id = p.case_id AND ar.intent_id = p.intent_id
    GROUP BY c.case_id, c.run_id, c.attempt_id, c.work_key
)
SELECT case_id, run_id, attempt_id, job_kind, stage, operation, adapter,
       count(*) AS activities, sum(state = 'succeeded') AS succeeded,
       sum(definition_bytes) AS definition_bytes,
       coalesce(sum(canonical_items), 0) AS canonical_items,
       coalesce(sum(archive_facts), 0) AS archive_facts,
       coalesce(sum(link_count), 0) AS execution_links,
       min(first_link - unixepoch(started_at)) AS first_link_offset_s,
       max(last_link - unixepoch(started_at)) AS last_link_offset_s,
       unixepoch(finished_at) - unixepoch(started_at) AS job_seconds
FROM activity
LEFT JOIN links USING (case_id, run_id, attempt_id, work_key)
LEFT JOIN projection USING (case_id, run_id, attempt_id, work_key)
GROUP BY case_id, run_id, attempt_id, job_kind, stage, operation, adapter, started_at, finished_at
ORDER BY started_at, run_id, attempt_id, stage, operation, adapter;
