INSERT OR IGNORE INTO structure_view_inputs (
    derived_source_id,
    parent_source_id,
    parent_revision
)
SELECT
    lineage.derived_data_source_id,
    lineage.parent_data_source_id,
    MAX(parent_revision.revision)
FROM nested_evidence_lineage AS lineage
JOIN data_sources AS derived
  ON derived.id = lineage.derived_data_source_id
JOIN data_sources AS parent
  ON parent.id = lineage.parent_data_source_id
 AND parent.case_id = derived.case_id
JOIN source_revisions AS parent_revision
  ON parent_revision.source_id = lineage.parent_data_source_id
WHERE lineage.derived_data_source_id IS NOT NULL
GROUP BY lineage.derived_data_source_id, lineage.parent_data_source_id;
