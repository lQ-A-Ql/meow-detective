DROP TRIGGER lineage_reference_insert_binding;

-- Scalar kind guards avoid creating an IN-list temporary B-tree per reference.
-- Keep both observation predicates and all existing binding checks.
CREATE TRIGGER lineage_reference_insert_binding BEFORE INSERT ON lineage_evidence_refs
WHEN ((NEW.kind='source_revision' OR NEW.kind='observation') AND NOT EXISTS (
    SELECT 1 FROM data_sources AS source JOIN source_revisions AS revision ON revision.source_id=source.id
    WHERE source.case_id=NEW.case_id AND source.id=json_extract(NEW.reference_json,'$.sourceRevision.sourceId')
        AND json_extract(NEW.reference_json,'$.sourceRevision.caseId')=NEW.case_id
        AND revision.revision=json_extract(NEW.reference_json,'$.sourceRevision.revision')
        AND revision.revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=source.id)
)) OR ((NEW.kind='file' OR NEW.kind='artifact' OR NEW.kind='timeline'
    OR NEW.kind='finding' OR NEW.kind='report' OR NEW.kind='target') AND NOT EXISTS (
    SELECT 1 FROM lineage_generation_receipts AS receipt
    JOIN data_sources AS source ON source.id=receipt.source_id AND source.case_id=receipt.case_id
    WHERE receipt.case_id=NEW.case_id AND json_extract(NEW.reference_json,'$.generation.sourceRevision.caseId')=NEW.case_id
        AND receipt.source_id=json_extract(NEW.reference_json,'$.generation.sourceRevision.sourceId')
        AND receipt.source_revision=json_extract(NEW.reference_json,'$.generation.sourceRevision.revision')
        AND receipt.generation=json_extract(NEW.reference_json,'$.generation.generation')
        AND receipt.source_revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=source.id)
)) OR (NEW.kind='receipt' AND NOT EXISTS (
    SELECT 1 FROM lineage_generation_receipts WHERE case_id=NEW.case_id AND receipt_key=NEW.ref_id
        AND json(reference_json)=json(json_extract(NEW.reference_json,'$.receipt'))
)) OR (NEW.kind='assertion' AND NOT EXISTS (
    SELECT 1 FROM provenance_assertion_versions WHERE case_id=NEW.case_id
        AND json_extract(NEW.reference_json,'$.identity.caseId')=NEW.case_id
        AND version_id=json_extract(NEW.reference_json,'$.identity.versionId')
        AND logical_key=json_extract(NEW.reference_json,'$.identity.logicalKey')
)) OR (NEW.kind='object_version' AND NOT EXISTS (
    SELECT 1 FROM storage_object_versions AS version
    JOIN storage_objects AS object ON object.id=version.storage_object_id
    WHERE object.case_id=NEW.case_id AND json_extract(NEW.reference_json,'$.caseId')=NEW.case_id
        AND version.id=json_extract(NEW.reference_json,'$.objectVersionId')
)) OR (NEW.kind='observation' AND NOT EXISTS (
    SELECT 1 FROM structure_observations WHERE case_id=NEW.case_id
        AND id=json_extract(NEW.reference_json,'$.observationId')
        AND source_id=json_extract(NEW.reference_json,'$.sourceRevision.sourceId')
        AND source_revision=json_extract(NEW.reference_json,'$.sourceRevision.revision') AND state='published'
))
BEGIN SELECT RAISE(ABORT, 'lineage evidence reference binding is invalid'); END;
