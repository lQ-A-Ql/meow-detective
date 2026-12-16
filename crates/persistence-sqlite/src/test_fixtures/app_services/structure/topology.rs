//! Typed observations of topology publication and its lineage bindings.

use crate::{session::read_conn, CaseReadAccess, DbResult};
use domain::structure::{RunOwner, SourceRevisionRef};
use rusqlite::params;
use std::collections::BTreeSet;

pub fn timeline_links(
    session: &(impl CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
) -> DbResult<BTreeSet<String>> {
    let mut statement = read_conn(session).prepare(
        "SELECT analysis_object_id FROM analysis_object_links
         WHERE analysis_kind='timeline_event' AND environment_object_id=?1
           AND evidence_source_id=?2 AND relation_kind='observed_on'",
    )?;
    let rows = statement.query_map(
        params![
            format!("source:{}@{}", source.source_id, source.revision),
            source.source_id
        ],
        |row| row.get(0),
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[derive(Debug, PartialEq, Eq)]
pub struct PublicationCounts {
    pub scopes: u64,
    pub memberships: u64,
    pub artifacts: u64,
    pub environments: u64,
    pub assertions: u64,
    pub versions: u64,
    pub executions: u64,
    pub receipts: u64,
    pub receipt_runs: u64,
    pub ledger_entries: u64,
}

pub fn publication_counts(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<PublicationCounts> {
    Ok(read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM linux_topology_scopes),(SELECT COUNT(*) FROM linux_topology_memberships),
         (SELECT COUNT(*) FROM linux_topology_artifacts),(SELECT COUNT(*) FROM environment_objects),
         (SELECT COUNT(*) FROM provenance_assertions),(SELECT COUNT(*) FROM provenance_assertion_versions),
         (SELECT COUNT(*) FROM execution_evidence_links),(SELECT COUNT(*) FROM structure_receipt_bodies),
         (SELECT COUNT(*) FROM structure_receipt_runs),(SELECT COUNT(*) FROM forensic_ledger)",[],|row|Ok(PublicationCounts{
            scopes:row.get(0)?,memberships:row.get(1)?,artifacts:row.get(2)?,environments:row.get(3)?,
            assertions:row.get(4)?,versions:row.get(5)?,executions:row.get(6)?,receipts:row.get(7)?,
            receipt_runs:row.get(8)?,ledger_entries:row.get(9)?,
         }))?)
}

pub fn membership_provenance(
    session: &(impl CaseReadAccess + ?Sized),
    scope_id: &str,
    source_id: &str,
) -> DbResult<String> {
    Ok(read_conn(session).query_row(
        "SELECT provenance_json FROM linux_topology_memberships WHERE scope_id=?1 AND data_source_id=?2",
        params![scope_id,source_id],|row|row.get(0),
    )?)
}

pub fn execution_link_ids(
    session: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    work_key: &str,
) -> DbResult<Vec<String>> {
    let mut statement = read_conn(session).prepare(
        "SELECT link_id FROM execution_evidence_links
         WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4 ORDER BY ledger_sequence",
    )?;
    let rows = statement.query_map(
        params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            work_key
        ],
        |row| row.get(0),
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn lineage_ledger_binding(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    sequence: u64,
    version_id: &str,
    link_id: &str,
) -> DbResult<bool> {
    Ok(read_conn(session).query_row(
        "SELECT EXISTS(SELECT 1 FROM forensic_ledger WHERE case_id=?1 AND sequence=?2 AND resource_id=?3
         AND action='lineage.assertion.publish')
         AND EXISTS(SELECT 1 FROM execution_evidence_links AS execution
         JOIN forensic_ledger AS ledger ON ledger.case_id=execution.case_id AND ledger.sequence=execution.ledger_sequence
         WHERE execution.case_id=?1 AND execution.link_id=?4 AND ledger.action='lineage.execution.record'
         AND ledger.resource_id=execution.link_id)",params![case_id,sequence,version_id,link_id],|row|row.get(0),
    )?)
}

pub fn verified_range_link_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM execution_evidence_links AS link
         JOIN lineage_evidence_refs AS subject ON subject.case_id=link.case_id AND subject.ref_id=link.subject_ref_id
         JOIN provenance_assertion_versions AS assertion ON assertion.case_id=link.case_id
         AND assertion.version_id=json_extract(subject.reference_json,'$.identity.versionId')
         WHERE json_extract(assertion.version_json,'$.definition.predicate')='verified-range'",[],|row|row.get(0),
    )?)
}

pub fn artifact_present(
    session: &(impl CaseReadAccess + ?Sized),
    artifact: &crate::repositories::linux_topology_artifact_repo::LinuxTopologyArtifactRecord,
) -> DbResult<bool> {
    Ok(read_conn(session).query_row(
        "SELECT EXISTS(SELECT 1 FROM linux_topology_artifacts WHERE scope_id=?1 AND data_source_id=?2 AND file_id=?3
         AND artifact_kind=?4 AND parser=?5 AND status=?6)",params![artifact.scope_id,artifact.data_source_id,
            artifact.file_id,artifact.artifact_kind,artifact.parser,artifact.status],|row|row.get(0),
    )?)
}

pub fn assertion_version_id(
    session: &(impl CaseReadAccess + ?Sized),
    assertion: &crate::repositories::provenance_assertion_repo::ProvenanceAssertionRecord,
) -> DbResult<String> {
    Ok(read_conn(session).query_row(
        "SELECT json_extract(details_json,'$.assertionVersionId') FROM provenance_assertions
         WHERE id=?1 AND case_id=?2 AND subject_id=?3 AND source_data_source_id=?4 AND relation_kind=?5",
         params![assertion.id,assertion.case_id,assertion.subject_id,assertion.source_data_source_id,assertion.relation_kind],|row|row.get(0),
    )?)
}
