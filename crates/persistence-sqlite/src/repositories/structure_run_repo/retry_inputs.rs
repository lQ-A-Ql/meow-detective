use std::collections::{BTreeMap, BTreeSet};

use domain::structure::RunOwner;
use rusqlite::params;

use super::{RunRepoResult, StructureRunRepo};

const SOURCES: &str = "
WITH RECURSIVE required(target_id,work_key) AS (
    SELECT activity.target_id,link.work_key
    FROM structure_run_activity_links AS link
    JOIN structure_activities AS activity ON activity.case_id=link.case_id
        AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
    WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
        AND activity.owner_id=?4 AND activity.target_id IN (SELECT value FROM json_each(?5))
    UNION
    SELECT required.target_id,dependency.dependency_key FROM required
    CROSS JOIN structure_run_activity_dependencies AS dependency
        ON dependency.case_id=?1 AND dependency.run_id=?2
        AND dependency.work_key=required.work_key
    UNION
    SELECT required.target_id,producer.work_key FROM required
    CROSS JOIN structure_run_activity_definitions AS definition ON definition.case_id=?1
        AND definition.run_id=?2 AND definition.work_key=required.work_key
    CROSS JOIN json_each(definition.definition_json,'$.work.inputCapabilityVersions') AS input
    CROSS JOIN structure_run_capabilities AS producer ON producer.case_id=?1 AND producer.run_id=?2
        AND producer.attempt_id=?3 AND producer.capability_id=input.value
), activities AS MATERIALIZED (
    SELECT required.target_id,activity.output_receipt,
        json_extract(definition.definition_json,'$.subject.revision.members') AS members,
        json_extract(definition.definition_json,'$.subject.capture.source.sourceId') AS capture,
        json_extract(definition.definition_json,'$.parameters.source.sourceId') AS parameter
    FROM required
    CROSS JOIN structure_run_activity_definitions AS definition ON definition.case_id=?1
        AND definition.run_id=?2 AND definition.work_key=required.work_key
    CROSS JOIN structure_run_activity_links AS link ON link.case_id=?1 AND link.run_id=?2
        AND link.attempt_id=?3 AND link.work_key=required.work_key
    CROSS JOIN structure_activities AS activity ON activity.case_id=?1
        AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
), sources(target_id,source_id) AS (
    SELECT target_id,capture FROM activities
    UNION
    SELECT target_id,parameter FROM activities
    UNION
    SELECT work.target_id,receipt.source_id
    FROM activities AS work
    CROSS JOIN structure_receipt_runs AS receipt ON receipt.case_id=?1 AND receipt.run_id=?2
        AND receipt.attempt_id=?3 AND receipt.owner_id=?4 AND receipt.receipt_id=work.output_receipt
    UNION
    SELECT work.target_id,json_extract(member.value,'$.capture.source.sourceId')
    FROM activities AS work CROSS JOIN json_each(work.members) AS member
    UNION
    SELECT work.target_id,json_extract(dependency.value,'$.sourceId')
    FROM activities AS work
    CROSS JOIN structure_receipt_runs AS receipt ON receipt.case_id=?1 AND receipt.run_id=?2
        AND receipt.attempt_id=?3 AND receipt.owner_id=?4 AND receipt.receipt_id=work.output_receipt
    CROSS JOIN structure_receipt_bodies AS body ON body.case_id=?1 AND body.receipt_id=receipt.receipt_id
    CROSS JOIN json_each(body.receipt_json,'$.receipt.dependencyRevisions') AS dependency
)
SELECT target_id,source_id FROM sources WHERE source_id IS NOT NULL";

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn target_input_sources(
        &self,
        owner: &RunOwner,
        targets: &BTreeSet<String>,
    ) -> RunRepoResult<BTreeMap<String, BTreeSet<String>>> {
        owner.validate()?;
        if targets.len() > crate::repositories::structure_run_control_repo::MAX_CONTROL_TARGETS {
            return Err(super::RunRepoError::Limit("target input sources"));
        }
        for target in targets {
            super::storage::label(target)?;
        }
        let mut statement = self.conn.prepare_cached(SOURCES)?;
        let mut rows = statement.query(params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            owner.owner_id,
            serde_json::to_string(targets)?,
        ])?;
        let mut sources = BTreeMap::<String, BTreeSet<String>>::new();
        while let Some(row) = rows.next()? {
            sources.entry(row.get(0)?).or_default().insert(row.get(1)?);
        }
        Ok(sources)
    }
}
