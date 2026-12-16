use crate::{CaseReadAccess, CaseWriteAccess, DbResult};
use rusqlite::{params, OptionalExtension};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
pub struct CanonicalLineageSnapshot {
    pub versions: Vec<(String, String, String)>,
    pub groups: Vec<(String, String)>,
    pub supports: Vec<(String, String)>,
    pub heads: Vec<(String, String)>,
}

/// Observe every canonical fact while excluding the sealed native execution manifest.
pub fn canonical_lineage_snapshot(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<CanonicalLineageSnapshot> {
    let conn = crate::session::read_conn(session);
    let mut stmt = conn.prepare("SELECT version_id,relation_kind,version_json FROM provenance_assertion_versions WHERE version_json NOT LIKE '%sealed-native-execution-facts%' ORDER BY version_id")?;
    let versions = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let pairs = |sql: &str| -> DbResult<Vec<(String, String)>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    };
    Ok(CanonicalLineageSnapshot {
        versions,
        groups: pairs("SELECT group_id,group_json FROM evidence_support_groups ORDER BY group_id")?,
        supports: pairs("SELECT link_id,link_json FROM evidence_support_links WHERE assertion_version_id IN (SELECT version_id FROM provenance_assertion_versions WHERE version_json NOT LIKE '%sealed-native-execution-facts%') ORDER BY link_id")?,
        heads: pairs("SELECT logical_key,version_id FROM provenance_assertion_heads ORDER BY logical_key")?,
    })
}

pub fn assertion_versions(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<(String, String)>> {
    let mut stmt = crate::session::read_conn(session).prepare(
        "SELECT version_id,version_json FROM provenance_assertion_versions ORDER BY version_id",
    )?;
    let rows = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

pub fn canonical_fact_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<i64> {
    Ok(crate::session::read_conn(session).query_row("SELECT COUNT(*) FROM provenance_assertion_versions WHERE version_json NOT LIKE '%sealed-native-execution-facts%'", [], |row| row.get(0))?)
}

pub fn assertion_version_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM provenance_assertion_versions",
        [],
        |row| row.get(0),
    )?)
}

pub fn native_content_assertion_ids(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<Vec<String>> {
    let mut stmt = crate::session::read_conn(session).prepare("SELECT version_id FROM provenance_assertion_versions WHERE case_id=?1 AND json_extract(version_json,'$.definition.predicate')='native-operation-content' ORDER BY version_id")?;
    let rows = stmt
        .query_map([case_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

pub fn native_read_assertion_ids(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<Vec<String>> {
    let mut stmt = crate::session::read_conn(session).prepare("SELECT version_id FROM provenance_assertion_versions WHERE case_id=?1 AND json_extract(version_json,'$.definition.predicate') IN ('native-operation-content','native-range-content','native-read-attempt') ORDER BY ledger_sequence")?;
    let rows = stmt
        .query_map([case_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeRows {
    pub runs: u64,
    pub activities: u64,
    pub definitions: u64,
    pub receipt_bodies: u64,
    pub receipt_runs: u64,
    pub checkpoints: u64,
    pub bindings: u64,
    pub activity_links: u64,
    pub dependencies: u64,
    pub events: u64,
    pub capabilities: u64,
    pub target_results: u64,
}

/// Observe the fixed publication tables used by runtime atomicity assertions.
pub fn runtime_rows(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<RuntimeRows> {
    let conn = crate::session::read_conn(session);
    Ok(conn.query_row("SELECT (SELECT COUNT(*) FROM structure_runs),(SELECT COUNT(*) FROM structure_activities),(SELECT COUNT(*) FROM structure_run_activity_definitions),(SELECT COUNT(*) FROM structure_receipt_bodies),(SELECT COUNT(*) FROM structure_receipt_runs),(SELECT COUNT(*) FROM structure_run_activity_checkpoints),(SELECT COUNT(*) FROM structure_run_binding_progress),(SELECT COUNT(*) FROM structure_run_activity_links),(SELECT COUNT(*) FROM structure_run_activity_dependencies),(SELECT COUNT(*) FROM structure_run_events),(SELECT COUNT(*) FROM structure_run_capabilities),(SELECT COUNT(*) FROM structure_run_targets)", [], |row| Ok(RuntimeRows { runs:row.get(0)?, activities:row.get(1)?, definitions:row.get(2)?, receipt_bodies:row.get(3)?, receipt_runs:row.get(4)?, checkpoints:row.get(5)?, bindings:row.get(6)?, activity_links:row.get(7)?, dependencies:row.get(8)?, events:row.get(9)?, capabilities:row.get(10)?, target_results:row.get(11)? }))?)
}

pub fn run_activity_link_count(
    session: &(impl CaseReadAccess + ?Sized),
    owner: &domain::structure::RunOwner,
) -> DbResult<usize> {
    Ok(crate::session::read_conn(session).query_row("SELECT COUNT(*) FROM structure_run_activity_links WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3", params![owner.key.case_id,owner.key.run_id,owner.attempt_id], |row| row.get(0))?)
}

pub fn activity_count(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    run_id: &str,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_activities WHERE case_id=?1 AND run_id=?2",
        [case_id, run_id],
        |row| row.get(0),
    )?)
}

pub fn running_activity_receipt_counts(
    session: &(impl CaseReadAccess + ?Sized),
    owner: &domain::structure::RunOwner,
) -> DbResult<(u64, u64)> {
    let run_id = owner
        .activity_run_id()
        .map_err(|error| crate::DbError::System(error.to_string()))?;
    Ok(crate::session::read_conn(session).query_row("SELECT COUNT(*),COUNT(output_receipt) FROM structure_activities WHERE case_id=?1 AND run_id=?2 AND state='running' AND owner_id=?3", params![owner.key.case_id,run_id,owner.owner_id], |row| Ok((row.get(0)?,row.get(1)?)))?)
}

pub fn succeeded_activity_receipts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<BTreeMap<String, String>> {
    let mut stmt = crate::session::read_conn(session).prepare("SELECT work_key,output_receipt FROM structure_activities WHERE state='succeeded' ORDER BY work_key")?;
    let rows = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

pub fn stored_activity_state(
    session: &(impl CaseReadAccess + ?Sized),
    run_id: &str,
    key: &str,
) -> DbResult<(String, Option<String>)> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT state,output_receipt FROM structure_activities WHERE run_id=?1 AND work_key=?2",
        [run_id, key],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

pub fn completed_activity_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_activities WHERE state='succeeded'",
        [],
        |row| row.get(0),
    )?)
}

pub fn graph_node_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<usize> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM graph_nodes",
        [],
        |row| row.get(0),
    )?)
}

pub fn investigation_link_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM analysis_object_links",
        [],
        |row| row.get(0),
    )?)
}

pub fn investigation_link_sources(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<String>> {
    let mut stmt = crate::session::read_conn(session).prepare(
        "SELECT DISTINCT evidence_source_id FROM analysis_object_links ORDER BY evidence_source_id",
    )?;
    let rows = stmt
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

pub fn failed_investigation_count(
    session: &(impl CaseReadAccess + ?Sized),
    failure: &str,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row("SELECT COUNT(*) FROM lineage_projection_intents WHERE projection='native-investigation-v1' AND state='failed' AND failure_code=?1", [failure], |row| row.get(0))?)
}

pub fn failed_projection_code(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Option<String>> {
    Ok(crate::session::read_conn(session)
        .query_row(
            "SELECT failure_code FROM lineage_projection_intents WHERE state='failed'",
            [],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

pub fn running_projection_lease(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<(u64, u64)> {
    Ok(crate::session::read_conn(session).query_row("SELECT lease_until_ms,completed_items FROM lineage_projection_intents WHERE state='running'", [], |row| Ok((row.get(0)?,row.get(1)?)))?)
}

pub fn running_projection_id(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<String> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT intent_id FROM lineage_projection_intents WHERE state='running'",
        [],
        |row| row.get(0),
    )?)
}

pub fn execution_link_count(
    session: &(impl CaseReadAccess + ?Sized),
    run: &str,
    key: &str,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM execution_evidence_links WHERE run_id=?1 AND work_key=?2",
        [run, key],
        |row| row.get(0),
    )?)
}

pub fn namespace_checkpoint_target(
    session: &(impl CaseReadAccess + ?Sized),
    case: &str,
    run: &str,
) -> DbResult<Option<String>> {
    Ok(crate::session::read_conn(session)
        .query_row(
            "SELECT target_id FROM structure_namespace_checkpoints WHERE case_id=?1 AND run_id=?2",
            [case, run],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn has_running_activity(
    session: &(impl CaseReadAccess + ?Sized),
    case: &str,
    run: &str,
) -> DbResult<bool> {
    Ok(crate::session::read_conn(session).query_row("SELECT EXISTS(SELECT 1 FROM structure_activities WHERE case_id=?1 AND run_id=?2 AND state='running')", [case,run], |row| row.get(0))?)
}

pub fn activity_state_event_sequence(
    session: &(impl CaseReadAccess + ?Sized),
    owner: &domain::structure::RunOwner,
    key: &str,
    state: &str,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row("SELECT sequence FROM structure_run_events WHERE case_id=?1 AND run_id=?2 AND work_key=?3 AND json_extract(event_json,'$.kind')='activity_state_changed' AND json_extract(event_json,'$.state')=?4", params![owner.key.case_id,owner.key.run_id,key,state], |row| row.get(0))?)
}

pub fn set_case_notes(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    notes: &str,
) -> DbResult<usize> {
    Ok(crate::session::write_conn(session)
        .execute("UPDATE cases SET notes=?2 WHERE id=?1", [case_id, notes])?)
}

pub fn case_notes(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<Option<String>> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT notes FROM cases WHERE id=?1",
        [case_id],
        |row| row.get(0),
    )?)
}

pub fn set_case_name(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    name: &str,
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("UPDATE cases SET name=?2 WHERE id=?1", [case_id, name])?;
    Ok(())
}

pub fn timeline_projection_states(
    session: &(impl CaseReadAccess + ?Sized),
    case: &str,
    source: &str,
    owner: &domain::structure::RunOwner,
) -> DbResult<Vec<(String, String, String)>> {
    let mut stmt = crate::session::read_conn(session).prepare("SELECT canonical.state,investigation.state,json_extract(version.version_json,'$.definition.payload.manifest.binding.receipt.id') FROM lineage_projection_intents canonical JOIN lineage_projection_intents investigation USING(case_id,assertion_version_id,manifest_sha256) JOIN provenance_assertion_versions version ON version.case_id=canonical.case_id AND version.version_id=canonical.assertion_version_id WHERE canonical.case_id=?1 AND canonical.projection='native-execution-facts-v1' AND investigation.projection='native-investigation-v1' AND json_extract(version.version_json,'$.definition.payload.manifest.binding.receipt.generation.sourceRevision.sourceId')=?2 AND EXISTS(SELECT 1 FROM structure_run_activity_definitions activity WHERE activity.case_id=canonical.case_id AND activity.run_id=?3 AND activity.work_key=json_extract(version.version_json,'$.definition.payload.manifest.binding.workKey') AND json_extract(activity.definition_json,'$.work.operationId')='process-artifacts') AND json_extract(version.version_json,'$.definition.payload.manifest.binding.owner.key.runId')=?3 AND json_extract(version.version_json,'$.definition.payload.manifest.binding.owner.attemptId')=?4")?;
    let rows = stmt
        .query_map(
            [case, source, &owner.key.run_id, &owner.attempt_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}
