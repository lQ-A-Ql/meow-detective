use std::collections::BTreeSet;

use domain::evidence_lineage::AssertionSemanticVersion;
use persistence_sqlite::{
    repositories::provenance_assertion_repo::ProvenanceAssertionRepo, DbError,
};
use rusqlite::{params, Transaction};
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::super::LineagePublicationResult;

pub(super) fn source(
    transaction: &Transaction<'_>,
    facts: &SourceTopologyFacts,
    publication: &AssertionSemanticVersion,
) -> LineagePublicationResult<()> {
    let source = &facts.capture.source;
    let private_scopes = [
        format!(
            "scope:physical-host:{}:{}",
            facts.projection_id, source.source_id
        ),
        format!("scope:os:{}:{}", facts.projection_id, source.source_id),
        format!("scope:vm:{}:{}:", facts.projection_id, source.source_id),
    ];
    transaction
        .execute(
            "DELETE FROM linux_topology_edges WHERE confidence='candidate'
             AND json_extract(provenance_json,'$.projection')='native-source-topology'
             AND json_extract(provenance_json,'$.sourceRevision.sourceId')=?1
             AND json_extract(provenance_json,'$.projectionId')=?2",
            params![source.source_id, facts.projection_id],
        )
        .map_err(DbError::from)?;
    for table in ["linux_topology_artifacts", "linux_topology_memberships"] {
        let confidence = if table == "linux_topology_memberships" {
            "AND confidence='candidate'"
        } else {
            ""
        };
        transaction
            .execute(
                &format!(
                    "DELETE FROM {table} WHERE data_source_id=?1 {confidence}
                 AND scope_id IN (
                    SELECT id FROM linux_topology_scopes WHERE case_id=?2 AND (
                        id=?3 OR id=?4 OR substr(id,1,length(?5))=?5
                        OR id=?6 OR id=?7 OR id=?8))"
                ),
                params![
                    source.source_id,
                    source.case_id,
                    private_scopes[0],
                    private_scopes[1],
                    private_scopes[2],
                    format!("scope:pve:{}", facts.projection_id),
                    format!("scope:kubernetes:{}", facts.projection_id),
                    format!("scope:ceph:{}", facts.projection_id),
                ],
            )
            .map_err(DbError::from)?;
    }
    obsolete_assertions(transaction, facts, &private_scopes, publication)
}

fn obsolete_assertions(
    transaction: &Transaction<'_>,
    facts: &SourceTopologyFacts,
    private_scopes: &[String; 3],
    publication: &AssertionSemanticVersion,
) -> LineagePublicationResult<()> {
    let source = &facts.capture.source;
    let current = facts
        .legacy_assertions
        .iter()
        .map(|assertion| assertion.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut statement = transaction
        .prepare(
            "SELECT id FROM provenance_assertions
         WHERE case_id=?1 AND source_data_source_id=?2 AND confidence='candidate'
            AND parser='linux.topology_projection' AND subject_domain='environment'
            AND (subject_id=?3 OR subject_id=?4
                OR substr(subject_id,1,length(?5))=?5
                OR subject_id=?6 OR subject_id=?7 OR subject_id=?8)",
        )
        .map_err(DbError::from)?;
    let ids = statement
        .query_map(
            params![
                source.case_id,
                source.source_id,
                private_scopes[0],
                private_scopes[1],
                private_scopes[2],
                format!("scope:pve:{}", facts.projection_id),
                format!("scope:kubernetes:{}", facts.projection_id),
                format!("scope:ceph:{}", facts.projection_id),
            ],
            |row| row.get::<_, String>(0),
        )
        .map_err(DbError::from)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(DbError::from)?;
    for id in ids {
        if !current.contains(id.as_str()) {
            ProvenanceAssertionRepo::new(transaction).retain_legacy_projection(
                transaction,
                publication,
                &id,
            )?;
            transaction
                .execute(
                    "DELETE FROM provenance_assertions
                 WHERE id=?1 AND case_id=?2 AND source_data_source_id=?3
                    AND confidence='candidate' AND parser='linux.topology_projection'",
                    params![id, source.case_id, source.source_id],
                )
                .map_err(DbError::from)?;
        }
    }
    Ok(())
}
