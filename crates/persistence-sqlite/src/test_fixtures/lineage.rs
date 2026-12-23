//! Semantic storage and instrumentation fixtures for evidence-lineage contracts.

use crate::{
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbError, DbResult,
};
use domain::{evidence_lineage::EvidenceRef, structure::SourceRevisionRef};
use rusqlite::params;
use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    Arc,
};

/// Closed set of persisted records checked by lineage atomicity tests.
#[derive(Debug, Clone, Copy)]
pub enum LineageRows {
    AssertionVersions,
    AssertionHeads,
    AssertionHeadHistory,
    SupportLinks,
    ProjectionIntents,
    Audit,
    Ledger,
    EvidenceRefs,
    ExecutionLinks,
    GenerationReceipts,
    SupportGroups,
    StructureRuns,
    AnalysisObjectLinks,
}

/// Count one fixed lineage record family without exposing a SQL query surface.
pub fn count(session: &(impl CaseReadAccess + ?Sized), rows: LineageRows) -> DbResult<u64> {
    let sql = match rows {
        LineageRows::AssertionVersions => "SELECT COUNT(*) FROM provenance_assertion_versions",
        LineageRows::AssertionHeads => "SELECT COUNT(*) FROM provenance_assertion_heads",
        LineageRows::AssertionHeadHistory => {
            "SELECT COUNT(*) FROM provenance_assertion_head_history"
        }
        LineageRows::SupportLinks => "SELECT COUNT(*) FROM evidence_support_links",
        LineageRows::ProjectionIntents => "SELECT COUNT(*) FROM lineage_projection_intents",
        LineageRows::Audit => "SELECT COUNT(*) FROM audit_log",
        LineageRows::Ledger => "SELECT COUNT(*) FROM forensic_ledger",
        LineageRows::EvidenceRefs => "SELECT COUNT(*) FROM lineage_evidence_refs",
        LineageRows::ExecutionLinks => "SELECT COUNT(*) FROM execution_evidence_links",
        LineageRows::GenerationReceipts => "SELECT COUNT(*) FROM lineage_generation_receipts",
        LineageRows::SupportGroups => "SELECT COUNT(*) FROM evidence_support_groups",
        LineageRows::StructureRuns => "SELECT COUNT(*) FROM structure_runs",
        LineageRows::AnalysisObjectLinks => "SELECT COUNT(*) FROM analysis_object_links",
    };
    Ok(read_conn(session).query_row(sql, [], |row| row.get(0))?)
}

pub fn archive_lookup<M: crate::CaseAccessMode>(
    repo: &crate::repositories::EvidenceLineageRepo<'_, M>,
    registrations: &[crate::repositories::LineageArchiveRegistration],
    index: crate::repositories::LineageArchiveIndex,
    id: &str,
) -> crate::repositories::LineageRepoResult<Option<(u64, crate::repositories::LineageArchiveRecord)>>
{
    repo.archive_lookup(registrations, index, id)
}

/// Read the exact persisted revision content with its registered case binding.
pub fn source_revision_json(
    session: &(impl CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
) -> DbResult<String> {
    Ok(read_conn(session).query_row(
        "SELECT revision.content_json FROM source_revisions AS revision
         JOIN data_sources AS source ON source.id=revision.source_id
         WHERE source.case_id=?1 AND revision.source_id=?2 AND revision.revision=?3",
        params![source.case_id, source.source_id, source.revision],
        |row| row.get(0),
    )?)
}

/// Count source revisions, including orphan rows after registered-source deletion.
pub fn source_revision_count(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    source_id: &str,
) -> DbResult<u64> {
    let conn = read_conn(session);
    let different_case: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM data_sources WHERE id=?1 AND case_id<>?2)",
        params![source_id, case_id],
        |row| row.get(0),
    )?;
    if different_case {
        return Err(DbError::System(
            "source revision belongs to another case".into(),
        ));
    }
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM source_revisions WHERE source_id=?1",
        [source_id],
        |row| row.get(0),
    )?)
}

/// Read immutable version content and its stored relation and ledger position.
pub fn stored_version(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    version_id: &str,
) -> DbResult<(String, String, u64)> {
    Ok(read_conn(session).query_row(
        "SELECT version_json,relation_kind,ledger_sequence FROM provenance_assertion_versions
         WHERE case_id=?1 AND version_id=?2",
        params![case_id, version_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?)
}

/// Read the stored subject JSON without decoding or normalizing the version.
pub fn stored_subject(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    version_id: &str,
) -> DbResult<String> {
    Ok(read_conn(session).query_row(
        "SELECT json_extract(version_json,'$.definition.subject')
         FROM provenance_assertion_versions WHERE case_id=?1 AND version_id=?2",
        params![case_id, version_id],
        |row| row.get(0),
    )?)
}

/// Read assertion identities and stored JSON in deterministic identity order.
pub fn assertion_rows(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<Vec<(String, String)>> {
    let mut statement = read_conn(session).prepare(
        "SELECT version_id, version_json FROM provenance_assertion_versions ORDER BY version_id",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Read support-group identities and stored JSON in deterministic identity order.
pub fn support_group_rows(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<(String, String)>> {
    let mut statement = read_conn(session)
        .prepare("SELECT group_id, group_json FROM evidence_support_groups ORDER BY group_id")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Read support-link identities and stored JSON in deterministic identity order.
pub fn support_link_rows(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<(String, String)>> {
    let mut statement = read_conn(session)
        .prepare("SELECT link_id, link_json FROM evidence_support_links ORDER BY link_id")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Observe preparations that read checkpoint bodies, allowing every operation.
pub fn checkpoint_reads(session: &mut CaseWriteSession) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    session
        .test_connection_mut()
        .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                rusqlite::hooks::AuthAction::Read {
                    table_name: "structure_run_activity_checkpoints",
                    column_name: "checkpoint_json",
                    ..
                }
            ) {
                counter.fetch_add(1, Ordering::Relaxed);
            }
            rusqlite::hooks::Authorization::Allow
        }))
        .expect("install checkpoint read observation");
    count
}

/// Count executed body reads for exactly one evidence reference.
pub fn reference_body_reads(
    session: &mut CaseWriteSession,
    reference: &EvidenceRef,
) -> Arc<AtomicUsize> {
    let count = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&count);
    let reference_id = reference.canonical_id().expect("valid evidence reference");
    let expected = format!(
        "SELECT reference_json FROM lineage_evidence_refs WHERE case_id='{}' AND ref_id='{}'",
        reference.case_id().replace('\'', "''"),
        reference_id.replace('\'', "''"),
    );
    session
        .test_connection_mut()
        .trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE,
            Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                if let rusqlite::trace::TraceEvent::Profile(statement, _) = event {
                    if statement.expanded_sql().as_deref() == Some(expected.as_str()) {
                        counter.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }),
        )
        .expect("install reference body read observation");
    count
}

/// Begin counting SQLite virtual-machine operations on this session.
pub fn begin_counting(session: &mut CaseWriteSession) -> Arc<AtomicU64> {
    let operations = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&operations);
    session
        .test_connection_mut()
        .progress_handler(
            1,
            Some(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .expect("install lineage operation counter");
    operations
}

/// Remove the operation counter before returning its final value.
pub fn finish_counting(session: &mut CaseWriteSession, operations: &AtomicU64) -> u64 {
    session
        .test_connection_mut()
        .progress_handler(0, None::<fn() -> bool>)
        .expect("remove lineage operation counter");
    operations.load(Ordering::Relaxed)
}

/// Remove a snapshot checkpoint to test missing execution evidence.
pub fn delete_snapshot_checkpoint(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    receipt_id: &str,
) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "DELETE FROM structure_run_activity_checkpoints WHERE case_id=?1 AND checkpoint_id=?2",
        params![case_id, receipt_id],
    )?)
}

/// Expire a projection lease to test cached execution-authority invalidation.
pub fn set_projection_lease(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    intent_id: &str,
    lease_until_ms: u64,
) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "UPDATE lineage_projection_intents SET lease_until_ms=?3 WHERE case_id=?1 AND intent_id=?2",
        params![case_id, intent_id, lease_until_ms],
    )?)
}

/// Attempt an immutable-version update that the storage trigger must reject.
pub fn try_replace_version_body(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    version_id: &str,
) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "UPDATE provenance_assertion_versions SET version_json='{}' WHERE case_id=?1 AND version_id=?2",
        params![case_id, version_id],
    )?)
}

/// Attempt replacement inserts that the immutable-version trigger must reject.
pub fn try_replace_all_versions(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "INSERT OR REPLACE INTO provenance_assertion_versions
         SELECT * FROM provenance_assertion_versions",
        [],
    )?)
}

/// Remove the ledger to inject a publication persistence failure.
pub fn drop_ledger(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch("DROP TABLE forensic_ledger;")?;
    Ok(())
}

/// Attempt a source-reference insert without the repository registration path.
pub fn try_insert_unregistered_source_ref(
    session: &(impl CaseWriteAccess + ?Sized),
    reference: &EvidenceRef,
) -> DbResult<usize> {
    let reference_id = reference
        .canonical_id()
        .map_err(|error| DbError::System(error.to_string()))?;
    let json =
        serde_json::to_string(reference).map_err(|error| DbError::System(error.to_string()))?;
    Ok(write_conn(session).execute(
        "INSERT INTO lineage_evidence_refs(case_id,ref_id,kind,reference_json)
         VALUES (?1,?2,'source_revision',?3)",
        params![reference.case_id(), reference_id, json],
    )?)
}

/// Attempt an object-mapping update that immutable storage must reject.
pub fn try_replace_object_mapping(
    session: &(impl CaseWriteAccess + ?Sized),
    object_version_id: &str,
    mapping: &str,
) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "UPDATE storage_object_versions SET mapping_sha256=?2 WHERE id=?1",
        params![object_version_id, mapping],
    )?)
}

/// Alter the stored payload to exercise semantic hash verification.
pub fn corrupt_version_body(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    version_id: &str,
    ignore_constraints: bool,
) -> DbResult<usize> {
    let conn = write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS provenance_assertion_versions_no_update;")?;
    if ignore_constraints {
        conn.execute_batch("PRAGMA ignore_check_constraints=ON;")?;
    }
    Ok(conn.execute(
        "UPDATE provenance_assertion_versions
         SET version_json=json_set(version_json,'$.definition.payload.observation','changed')
         WHERE case_id=?1 AND version_id=?2",
        params![case_id, version_id],
    )?)
}

/// Alter the stored relation to exercise indexed-relation verification.
pub fn corrupt_version_relation(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    version_id: &str,
) -> DbResult<usize> {
    let conn = write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS provenance_assertion_versions_no_update;")?;
    Ok(conn.execute(
        "UPDATE provenance_assertion_versions SET relation_kind='observation'
         WHERE case_id=?1 AND version_id=?2",
        params![case_id, version_id],
    )?)
}

/// Alter one ledger entry to exercise publication replay verification.
pub fn corrupt_ledger_details(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    sequence: u64,
) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "UPDATE forensic_ledger SET details='{}' WHERE case_id=?1 AND sequence=?2",
        params![case_id, sequence],
    )?)
}
