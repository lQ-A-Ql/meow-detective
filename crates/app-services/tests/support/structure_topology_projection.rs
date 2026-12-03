use std::collections::BTreeSet;

use domain::structure::RunOwner;
use persistence_source::{
    analysis_results::AnalysisResult, fjall::ScanDirection::Forward, runtime::open_source_read_only,
};
use persistence_sqlite::repositories::{
    environment_object_repo::EnvironmentObjectRepo,
    evidence_lineage_repo::{EvidenceLineageRepo, LineagePageRequest},
    linux_topology_membership_repo::LinuxTopologyMembershipRepo,
    linux_topology_scope_repo::LinuxTopologyScopeRepo,
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::RunActivity,
};
use source_reconstruction::cluster_service::SourceTopologyFacts;

use crate::fixture::Fixture;

pub fn assert_timeline_links(fixture: &Fixture, facts: &SourceTopologyFacts) {
    let source = &facts.capture.source;
    let id = &source.source_id;
    let native = open_source_read_only(fixture.root.path(), id).unwrap();
    let page = native
        .timeline_list_by_time(&native.snapshot(), id, None, Forward, 128)
        .unwrap();
    assert!(page.next_cursor.is_none());
    let expected: BTreeSet<_> = page.records.into_iter().map(|record| record.id).collect();
    let environment = format!("source:{id}@{}", source.revision);
    let mut query = fixture
        .connection
        .prepare(
            "SELECT analysis_object_id FROM analysis_object_links
         WHERE analysis_kind='timeline_event' AND environment_object_id=?1
           AND evidence_source_id=?2 AND relation_kind='observed_on'",
        )
        .unwrap();
    let rows = query
        .query_map([environment, id.clone()], |row| row.get(0))
        .unwrap();
    let linked: BTreeSet<String> = rows.collect::<Result<_, _>>().unwrap();
    assert_eq!(linked, expected);
}

pub fn publication_counts(fixture: &Fixture) -> Vec<u64> {
    [
        "linux_topology_scopes",
        "linux_topology_memberships",
        "linux_topology_artifacts",
        "environment_objects",
        "provenance_assertions",
        "provenance_assertion_versions",
        "execution_evidence_links",
        "structure_receipt_bodies",
        "structure_receipt_runs",
        "forensic_ledger",
    ]
    .map(|table| {
        fixture
            .connection
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    })
    .to_vec()
}

pub fn assert_read_models(fixture: &Fixture, facts: &SourceTopologyFacts) {
    let source = &facts.capture.source;
    let environment = EnvironmentObjectRepo::new(&fixture.connection)
        .find(&format!("source:{}@{}", source.source_id, source.revision))
        .unwrap()
        .unwrap();
    assert_eq!(environment.case_id, source.case_id);
    assert_eq!(environment.object_kind, "os_instance");
    assert_eq!(environment.status, "ready");
    let provenance: serde_json::Value = serde_json::from_str(&environment.provenance_json).unwrap();
    assert_eq!(provenance["dataSourceId"], source.source_id);
    assert_eq!(provenance["projection"], "source_revision_index");
    assert_eq!(
        provenance["sourceRevision"],
        serde_json::to_value(source).unwrap()
    );
    let version = EvidenceLineageRepo::new(&fixture.connection)
        .version(
            &fixture.case_id.0,
            provenance["assertionVersionId"].as_str().unwrap(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        version.version.definition().predicate,
        "native-source-topology"
    );
    assert_eq!(
        version.version.definition().payload,
        serde_json::to_value(facts).unwrap()
    );
    let scopes = LinuxTopologyScopeRepo::new(&fixture.connection);
    let memberships = LinuxTopologyMembershipRepo::new(&fixture.connection);
    for scope in &facts.scopes {
        let stored = scopes
            .find_summary(&fixture.case_id.0, &scope.id)
            .unwrap()
            .unwrap();
        assert_eq!(stored.scope_kind, scope.scope_kind);
        assert!(memberships
            .find_source_ids(&scope.id)
            .unwrap()
            .contains(&facts.capture.source.source_id));
        let member_json: String = fixture
            .connection
            .query_row(
                "SELECT provenance_json
                 FROM linux_topology_memberships WHERE scope_id=?1 AND data_source_id=?2",
                rusqlite::params![scope.id, facts.capture.source.source_id],
                |row| row.get(0),
            )
            .unwrap();
        let member: serde_json::Value = serde_json::from_str(&member_json).unwrap();
        assert_eq!(
            member["assertionVersionId"],
            version.version.identity().version_id()
        );
        assert_eq!(member["sourceRevision"], provenance["sourceRevision"]);
        assert_eq!(member["projectionId"], facts.projection_id);
    }
    for artifact in &facts.artifacts {
        let present: bool = fixture
            .connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM linux_topology_artifacts
             WHERE scope_id=?1 AND data_source_id=?2 AND file_id=?3
               AND artifact_kind=?4 AND parser=?5 AND status=?6)",
                rusqlite::params![
                    artifact.scope_id,
                    artifact.data_source_id,
                    artifact.file_id,
                    artifact.artifact_kind,
                    artifact.parser,
                    artifact.status
                ],
                |row| row.get(0),
            )
            .unwrap();
        assert!(present);
    }
    for assertion in &facts.legacy_assertions {
        let version_id: String = fixture
            .connection
            .query_row(
                "SELECT json_extract(details_json,'$.assertionVersionId')
             FROM provenance_assertions
             WHERE id=?1 AND case_id=?2 AND subject_id=?3
               AND source_data_source_id=?4 AND relation_kind=?5",
                rusqlite::params![
                    assertion.id,
                    assertion.case_id,
                    assertion.subject_id,
                    assertion.source_data_source_id,
                    assertion.relation_kind
                ],
                |row| row.get(0),
            )
            .unwrap();
        let version = EvidenceLineageRepo::new(&fixture.connection)
            .version(&fixture.case_id.0, &version_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            version.version.definition().payload,
            serde_json::to_value(assertion).unwrap()
        );
    }
}

pub fn assert_lineage(
    fixture: &Fixture,
    owner: &RunOwner,
    activity: &RunActivity,
    output: &AnalysisResult,
    facts: &SourceTopologyFacts,
) {
    let receipt = &output.receipt;
    assert_eq!(receipt.source_revision, facts.capture.source);
    assert_eq!(receipt.attempt.attempt_id, owner.attempt_id);
    assert_eq!(receipt.attempt.owner, owner.owner_id);
    assert_eq!(
        StructureReceiptRepo::new(&fixture.connection)
            .get_for_run(owner, &receipt.id)
            .unwrap(),
        Some(StoredStructureReceipt::Snapshot(receipt.clone()))
    );
    let mut statement = fixture
        .connection
        .prepare(
            "SELECT link_id FROM execution_evidence_links
         WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4
         ORDER BY ledger_sequence",
        )
        .unwrap();
    let ids = statement
        .query_map(
            rusqlite::params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                activity.registration.activity.work_key
            ],
            |row| row.get::<_, String>(0),
        )
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let repository = EvidenceLineageRepo::new(&fixture.connection);
    let snapshot = repository.snapshot(&fixture.case_id.0).unwrap();
    let mut topology = 0;
    let mut assertions = 0;
    for id in ids {
        let link = repository
            .execution_link(&fixture.case_id.0, &id)
            .unwrap()
            .unwrap();
        assert_eq!(link.verification().receipt().id(), receipt.id);
        let identity = link.subject().assertion_identity().unwrap();
        let version = repository
            .version(identity.case_id(), identity.version_id())
            .unwrap()
            .unwrap();
        let definition = version.version.definition();
        match definition.predicate.as_str() {
            "native-source-topology" => {
                assert_eq!(definition.payload, output.output);
                topology += 1;
            }
            "native-topology-assertion" => assertions += 1,
            _ => continue,
        }
        assert!(repository
            .executions(link.subject(), &snapshot, LineagePageRequest::default())
            .unwrap()
            .items
            .contains(&link));
        let bound: bool = fixture
            .connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM forensic_ledger
             WHERE case_id=?1 AND sequence=?2 AND resource_id=?3
               AND action='lineage.assertion.publish')
             AND EXISTS(SELECT 1 FROM execution_evidence_links AS execution
               JOIN forensic_ledger AS ledger ON ledger.case_id=execution.case_id
                 AND ledger.sequence=execution.ledger_sequence
               WHERE execution.case_id=?1 AND execution.link_id=?4
                 AND ledger.action='lineage.execution.record'
                 AND ledger.resource_id=execution.link_id)",
                rusqlite::params![
                    identity.case_id(),
                    version.ledger_sequence,
                    identity.version_id(),
                    id
                ],
                |row| row.get(0),
            )
            .unwrap();
        assert!(bound);
    }
    assert_eq!(topology, 1);
    assert_eq!(assertions, facts.legacy_assertions.len());
}
