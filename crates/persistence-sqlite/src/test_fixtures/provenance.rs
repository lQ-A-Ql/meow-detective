//! Semantic fixtures for provenance assertion projections and their analysis links.

use crate::{
    repositories::provenance_assertion_repo::ProvenanceAssertionRecord,
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, DbResult,
};

/// Read the persisted projection without exposing SQLite row access to integration tests.
pub fn projection_record(
    session: &(impl CaseReadAccess + ?Sized),
    assertion_id: &str,
) -> DbResult<ProvenanceAssertionRecord> {
    Ok(read_conn(session).query_row(
        "SELECT id, case_id, subject_domain, subject_id, relation_kind,
                source_data_source_id, source_file_id, confidence, basis, parser,
                parser_version, content_digest, details_json
         FROM provenance_assertions WHERE id=?1",
        [assertion_id],
        |row| {
            Ok(ProvenanceAssertionRecord {
                id: row.get(0)?,
                case_id: row.get(1)?,
                subject_domain: row.get(2)?,
                subject_id: row.get(3)?,
                relation_kind: row.get(4)?,
                source_data_source_id: row.get(5)?,
                source_file_id: row.get(6)?,
                confidence: row.get(7)?,
                basis: row.get(8)?,
                parser: row.get(9)?,
                parser_version: row.get(10)?,
                content_digest: row.get(11)?,
                details_json: row.get(12)?,
            })
        },
    )?)
}

/// Count admitted provenance projections, including duplicate or unexpected rows.
pub fn projection_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(
        read_conn(session).query_row("SELECT COUNT(*) FROM provenance_assertions", [], |row| {
            row.get(0)
        })?,
    )
}

/// Link an artifact to a provenance assertion before testing projection replacement.
pub fn insert_artifact_support_link(
    session: &(impl CaseWriteAccess + ?Sized),
    artifact_id: &str,
    assertion_id: &str,
) -> DbResult<()> {
    write_conn(session).execute(
        "INSERT INTO analysis_object_links (
            analysis_object_id, analysis_kind, relation_kind, provenance_assertion_id
         ) VALUES (?1, 'artifact', 'supported_by', ?2)",
        [artifact_id, assertion_id],
    )?;
    Ok(())
}

/// Count analysis objects retaining their link to the specified provenance assertion.
pub fn analysis_link_count(
    session: &(impl CaseReadAccess + ?Sized),
    assertion_id: &str,
) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM analysis_object_links WHERE provenance_assertion_id=?1",
        [assertion_id],
        |row| row.get(0),
    )?)
}

/// Count immutable semantic versions after a digest publication attempt.
pub fn assertion_version_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM provenance_assertion_versions",
        [],
        |row| row.get(0),
    )?)
}

/// Reject the digest projection write to verify publication and projection atomicity.
pub fn reject_digest_projection_writes(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch(
        "CREATE TEMP TRIGGER fail_digest_projection
         BEFORE INSERT ON evidence_digests
         BEGIN SELECT RAISE(ABORT, 'injected digest projection failure'); END;",
    )?;
    Ok(())
}
