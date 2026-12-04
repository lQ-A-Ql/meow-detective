use std::collections::BTreeSet;

use domain::structure::RunOwner;
use rusqlite::params;

use super::{RunRepoResult, StructureRunRepo};

const SOURCES: &str = "
WITH RECURSIVE required(work_key) AS (
    SELECT link.work_key
    FROM structure_run_activity_links AS link
    JOIN structure_activities AS activity ON activity.case_id=link.case_id
        AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
    WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
        AND activity.target_id=?4
    UNION
    SELECT dependency.dependency_key FROM required
    JOIN structure_run_activity_dependencies AS dependency
        ON dependency.case_id=?1 AND dependency.run_id=?2
        AND dependency.work_key=required.work_key
    UNION
    SELECT producer.work_key FROM required
    JOIN structure_run_activity_definitions AS definition ON definition.case_id=?1
        AND definition.run_id=?2 AND definition.work_key=required.work_key
    JOIN json_each(definition.definition_json,'$.work.inputCapabilityVersions') AS input
    JOIN structure_run_capabilities AS producer ON producer.case_id=?1 AND producer.run_id=?2
        AND producer.attempt_id=?3 AND producer.capability_id=input.value
), activities AS (
    SELECT definition.definition_json,activity.output_receipt
    FROM required
    JOIN structure_run_activity_definitions AS definition ON definition.case_id=?1
        AND definition.run_id=?2 AND definition.work_key=required.work_key
    JOIN structure_run_activity_links AS link ON link.case_id=?1 AND link.run_id=?2
        AND link.attempt_id=?3 AND link.work_key=required.work_key
    JOIN structure_activities AS activity ON activity.case_id=?1
        AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
), sources(source_id) AS (
    SELECT json_extract(work.definition_json,'$.subject.capture.source.sourceId')
    FROM activities AS work
    UNION
    SELECT json_extract(work.definition_json,'$.parameters.source.sourceId')
    FROM activities AS work
    UNION
    SELECT receipt.source_id
    FROM activities AS work
    JOIN structure_receipts AS receipt ON receipt.case_id=?1 AND receipt.run_id=?2
        AND receipt.attempt_id=?3 AND receipt.receipt_id=work.output_receipt
    UNION
    SELECT json_extract(dependency.value,'$.sourceId')
    FROM activities AS work
    JOIN structure_receipts AS receipt ON receipt.case_id=?1 AND receipt.run_id=?2
        AND receipt.attempt_id=?3 AND receipt.receipt_id=work.output_receipt
    JOIN json_each(receipt.receipt_json,'$.receipt.dependencyRevisions') AS dependency
)
SELECT source_id FROM sources WHERE source_id IS NOT NULL ORDER BY source_id";

impl StructureRunRepo<'_> {
    pub fn target_input_source_ids(
        &self,
        owner: &RunOwner,
        target_id: &str,
    ) -> RunRepoResult<BTreeSet<String>> {
        owner.validate()?;
        super::storage::label(target_id)?;
        let mut statement = self.conn.prepare(SOURCES)?;
        let rows = statement.query_map(
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                target_id
            ],
            |row| row.get::<_, String>(0),
        )?;
        rows.collect::<Result<BTreeSet<_>, _>>().map_err(Into::into)
    }
}
