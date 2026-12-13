DROP TRIGGER lineage_execution_insert_binding;

CREATE TRIGGER lineage_execution_insert_binding BEFORE INSERT ON execution_evidence_links
WHEN NOT EXISTS (
    SELECT 1 FROM lineage_evidence_refs AS subject
    JOIN lineage_generation_receipts AS receipt ON receipt.case_id=subject.case_id
    JOIN structure_runs AS run ON run.case_id=subject.case_id AND run.run_id=NEW.run_id
    JOIN structure_run_activity_links AS activity_link ON activity_link.case_id=run.case_id
        AND activity_link.run_id=run.run_id AND activity_link.attempt_id=NEW.attempt_id
        AND activity_link.work_key=NEW.work_key
    JOIN structure_activities AS activity ON activity.case_id=activity_link.case_id
        AND activity.run_id=activity_link.activity_run_id AND activity.work_key=activity_link.work_key
    WHERE subject.case_id=NEW.case_id AND subject.ref_id=NEW.subject_ref_id
        AND receipt.receipt_key=NEW.receipt_key
        AND activity.owner_id=NEW.owner_id AND activity.attempt_id=NEW.attempt_id
        AND activity.state='succeeded' AND activity.output_receipt=receipt.receipt_id
        AND EXISTS(SELECT 1 FROM structure_receipt_runs AS usage
            WHERE usage.case_id=NEW.case_id AND usage.run_id=NEW.run_id
                AND usage.attempt_id=NEW.attempt_id AND usage.owner_id=NEW.owner_id
                AND usage.receipt_id=receipt.receipt_id)
        AND (
            (run.current_attempt_id=NEW.attempt_id AND run.owner_id=NEW.owner_id)
            OR EXISTS (
                SELECT 1 FROM lineage_projection_intents AS intent
                CROSS JOIN provenance_assertion_versions AS assertion ON assertion.case_id=intent.case_id
                    AND assertion.version_id=intent.assertion_version_id
                CROSS JOIN lineage_evidence_refs AS manifest_ref ON manifest_ref.case_id=assertion.case_id
                    AND CAST(json_extract(manifest_ref.reference_json,'$.identity.versionId') AS TEXT)=assertion.version_id
                CROSS JOIN execution_evidence_links AS original ON original.case_id=intent.case_id
                    AND original.subject_ref_id=manifest_ref.ref_id
                    AND original.run_id=NEW.run_id AND original.attempt_id=NEW.attempt_id
                    AND original.owner_id=NEW.owner_id AND original.work_key=NEW.work_key
                    AND original.receipt_key=NEW.receipt_key
                WHERE intent.case_id=NEW.case_id AND intent.projection='native-execution-facts-v1'
                    AND intent.state='running'
                    AND json_extract(manifest_ref.reference_json,'$.identity.versionId') IS NOT NULL
                    AND json_extract(assertion.version_json,'$.definition.predicate')='sealed-native-execution-facts'
            )
        )
        AND json(subject.reference_json)=json(json_extract(NEW.link_json,'$.subject'))
        AND json(receipt.reference_json)=json(json_extract(NEW.link_json,'$.verification.receipt'))
) OR NOT EXISTS (
    SELECT 1 FROM forensic_ledger WHERE case_id=NEW.case_id AND sequence=NEW.ledger_sequence
        AND action='lineage.execution.record' AND resource_id=NEW.link_id
)
BEGIN SELECT RAISE(ABORT, 'lineage execution publication binding is invalid'); END;
