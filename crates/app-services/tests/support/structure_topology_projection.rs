use persistence_sqlite::test_fixtures as fixture_queries;
use std::collections::BTreeSet;

use domain::structure::RunOwner;
use persistence_source::{
    analysis_results::AnalysisResult, runtime::open_source_read_only, store::ScanDirection::Forward,
};
use persistence_sqlite::repositories::EnvironmentObjectRepo;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::LineagePageRequest;
use persistence_sqlite::repositories::LinuxTopologyMembershipRepo;
use persistence_sqlite::repositories::LinuxTopologyScopeRepo;
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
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
    let linked = fixture_queries::timeline_links(&fixture.connection, source).unwrap();
    assert_eq!(linked, expected);
}

pub fn publication_counts(fixture: &Fixture) -> fixture_queries::PublicationCounts {
    fixture_queries::publication_counts(&fixture.connection).unwrap()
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
        let member_json = fixture_queries::membership_provenance(
            &fixture.connection,
            &scope.id,
            &facts.capture.source.source_id,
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
        let present = fixture_queries::artifact_present(&fixture.connection, artifact).unwrap();
        assert!(present);
    }
    for assertion in &facts.assertions {
        let version_id =
            fixture_queries::assertion_version_id(&fixture.connection, assertion).unwrap();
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
    let ids = fixture_queries::execution_link_ids(
        &fixture.connection,
        owner,
        &activity.registration.activity.work_key,
    )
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
        let bound = fixture_queries::lineage_ledger_binding(
            &fixture.connection,
            identity.case_id(),
            version.ledger_sequence,
            identity.version_id(),
            &id,
        )
        .unwrap();
        assert!(bound);
    }
    assert_eq!(topology, 1);
    assert_eq!(assertions, facts.assertions.len());
}
