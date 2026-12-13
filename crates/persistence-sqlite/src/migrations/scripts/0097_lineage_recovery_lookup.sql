CREATE INDEX idx_lineage_assertion_reference
ON lineage_evidence_refs(case_id, CAST(json_extract(reference_json,'$.identity.versionId') AS TEXT))
WHERE json_extract(reference_json,'$.identity.versionId') IS NOT NULL;
