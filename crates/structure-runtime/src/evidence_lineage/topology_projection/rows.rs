use persistence_sqlite::{
    repositories::{
        linux_topology_artifact_repo::LinuxTopologyArtifactRecord,
        linux_topology_edge_repo::{LinuxTopologyEdgeRecord, LinuxTopologyEdgeRepo},
        linux_topology_membership_repo::{
            LinuxTopologyMembershipRecord, LinuxTopologyMembershipRepo,
        },
        linux_topology_scope_repo::{LinuxTopologyScopeRecord, LinuxTopologyScopeRepo},
    },
    DbError,
};
use rusqlite::{params, OptionalExtension, Transaction};
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::super::{LineagePublicationError, LineagePublicationResult};

pub(super) fn scope(
    transaction: &Transaction<'_>,
    record: &LinuxTopologyScopeRecord,
) -> LineagePublicationResult<()> {
    let existing: Option<(String, String)> = transaction
        .query_row(
            "SELECT case_id,scope_kind FROM linux_topology_scopes WHERE id=?1",
            [&record.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(DbError::from)?;
    match existing {
        None => LinuxTopologyScopeRepo::new(transaction).insert(record)?,
        Some((case, kind)) => {
            if case != record.case_id || kind != record.scope_kind {
                return Err(LineagePublicationError::Binding);
            }
            transaction
                .execute(
                    "UPDATE linux_topology_scopes SET name=?2,identity_state=?3,
                    identity_fingerprint=?4,status=?5,evidence_completeness=?6,
                    diagnostics_json=?7
                 WHERE id=?1 AND identity_state IN ('unproven','candidate')
                    AND NOT (status='ready' AND ?5<>'ready')",
                    params![
                        record.id,
                        record.name,
                        record.identity_state,
                        record.identity_fingerprint,
                        record.status,
                        record.evidence_completeness,
                        record.diagnostics_json,
                    ],
                )
                .map_err(DbError::from)?;
        }
    }
    Ok(())
}

pub(super) fn membership(
    transaction: &Transaction<'_>,
    record: &LinuxTopologyMembershipRecord,
    facts: &SourceTopologyFacts,
    version_id: &str,
) -> LineagePublicationResult<()> {
    let existing: bool = transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM linux_topology_memberships
         WHERE scope_id=?1 AND data_source_id=?2 AND role=?3)",
            params![record.scope_id, record.data_source_id, record.role],
            |row| row.get(0),
        )
        .map_err(DbError::from)?;
    if !existing {
        let mut record = record.clone();
        record.provenance_json = super::provenance(&record.provenance_json, facts, version_id)?;
        LinuxTopologyMembershipRepo::new(transaction).insert(&record)?;
    }
    Ok(())
}

pub(super) fn artifact(
    transaction: &Transaction<'_>,
    record: &LinuxTopologyArtifactRecord,
) -> LineagePublicationResult<()> {
    transaction
        .execute(
            "INSERT INTO linux_topology_artifacts (
            scope_id,data_source_id,file_id,layer,artifact_kind,parser,
            status,diagnostics_json,content_digest
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(scope_id,data_source_id,artifact_kind,file_id) DO UPDATE SET
            layer=excluded.layer,parser=excluded.parser,status=excluded.status,
            diagnostics_json=excluded.diagnostics_json,content_digest=excluded.content_digest",
            params![
                record.scope_id,
                record.data_source_id,
                record.file_id,
                record.layer,
                record.artifact_kind,
                record.parser,
                record.status,
                record.diagnostics_json,
                record.content_digest,
            ],
        )
        .map_err(DbError::from)?;
    Ok(())
}

pub(super) fn edge(
    transaction: &Transaction<'_>,
    record: &LinuxTopologyEdgeRecord,
    facts: &SourceTopologyFacts,
    version_id: &str,
) -> LineagePublicationResult<()> {
    let existing: bool = transaction
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM linux_topology_edges
             WHERE source_scope_id=?1 AND target_scope_id=?2 AND edge_kind=?3)",
            params![
                record.source_scope_id,
                record.target_scope_id,
                record.edge_kind,
            ],
            |row| row.get(0),
        )
        .map_err(DbError::from)?;
    if !existing {
        let mut record = record.clone();
        record.provenance_json = super::provenance(&record.provenance_json, facts, version_id)?;
        LinuxTopologyEdgeRepo::new(transaction).insert(&record)?;
    }
    Ok(())
}
