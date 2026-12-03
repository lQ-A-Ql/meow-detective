#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;
#[path = "support/structure_topology_import.rs"]
mod import;
#[path = "support/structure_topology_projection.rs"]
mod projection;

use std::collections::BTreeSet;

use domain::structure::{
    ActivityState, ResourceKind, RunState, StructureGoal, StructureInputRef, TargetFailure,
};
use persistence_sqlite::repositories::{
    ledger_repo::LedgerRepo, linux_topology_membership_repo::LinuxTopologyMembershipRepo,
    structure_run_repo::StructureRunRepo,
};
use structure_runtime::structure_run_service::submit_structure_run;

use fixture::Fixture;

#[test]
fn directory_import_publishes_queryable_topology_versions_and_preserves_every_file() {
    let fixture = Fixture::new();
    let run = import::directory_sources(&fixture, &["host"]);
    assert_eq!(run.state, RunState::Succeeded);
    let publications = import::topology_outputs(&fixture, &run.owner);
    assert_eq!(publications.len(), 1);
    let (activity, output, facts) = &publications[0];
    assert_eq!(facts.projection_id, facts.capture.acquisition_id.0);
    assert_eq!(facts.member_index, 0);
    assert_eq!(facts.scopes.len(), 5);
    assert_eq!(facts.artifacts.len(), 1);
    assert_eq!(
        activity.registration.activity.state,
        ActivityState::Succeeded
    );
    projection::assert_read_models(&fixture, facts);
    projection::assert_lineage(&fixture, &run.owner, activity, output, facts);
    projection::assert_timeline_links(&fixture, facts);
    import::assert_catalog_bytes(&fixture, &facts.capture);
    assert!(
        LedgerRepo::new(&fixture.connection)
            .verify(Some(&fixture.case_id.0))
            .unwrap()
            .valid
    );
}

#[test]
fn two_sources_in_one_run_retain_both_topology_scope_memberships() {
    let fixture = Fixture::new();
    let run = import::directory_sources(&fixture, &["first", "second"]);
    assert_eq!(run.state, RunState::Succeeded);
    let publications = import::topology_outputs(&fixture, &run.owner);
    assert_eq!(publications.len(), 2);
    let mut projections = BTreeSet::new();
    for (activity, output, facts) in &publications {
        assert_eq!(facts.projection_id, facts.capture.acquisition_id.0);
        assert!(projections.insert(facts.projection_id.clone()));
        projection::assert_read_models(&fixture, facts);
        projection::assert_lineage(&fixture, &run.owner, activity, output, facts);
        import::assert_catalog_bytes(&fixture, &facts.capture);
        for scope in &facts.scopes {
            assert_eq!(
                LinuxTopologyMembershipRepo::new(&fixture.connection)
                    .find_source_ids(&scope.id)
                    .unwrap(),
                vec![facts.capture.source.source_id.clone()]
            );
        }
    }
    let captures = publications
        .iter()
        .map(|(_, _, facts)| facts.capture.clone())
        .collect::<Vec<_>>();
    let shared_set = import::register_shared_set(&fixture, &captures);
    let mut submission = run.submission;
    submission.inputs = captures
        .iter()
        .cloned()
        .map(|capture| StructureInputRef::Registered { capture })
        .collect();
    submission.analysis_profiles.clear();
    submission.goals = BTreeSet::from([StructureGoal::Inventory]);
    let job = import::start_job(&fixture);
    let shared = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "shared-topology",
        Some(job.0.clone()),
    )
    .unwrap();
    assert!(shared.created);
    let owner = &shared.run.registration.owner;
    assert_eq!(import::execute(&fixture, owner), RunState::Succeeded);
    let shared_outputs = import::topology_outputs(&fixture, owner);
    assert_eq!(shared_outputs.len(), 2);
    for (activity, output, facts) in &shared_outputs {
        let index = captures
            .iter()
            .position(|capture| capture == &facts.capture)
            .unwrap();
        assert_eq!(facts.projection_id, shared_set);
        assert_eq!(facts.member_index, index as u32);
        assert_eq!(
            facts
                .scopes
                .iter()
                .map(|scope| scope.id.clone())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([
                format!("scope:pve:{shared_set}"),
                format!("scope:kubernetes:{shared_set}"),
                format!(
                    "scope:physical-host:{shared_set}:{}",
                    facts.capture.source.source_id
                ),
                format!("scope:os:{shared_set}:{}", facts.capture.source.source_id),
                format!(
                    "scope:vm:{shared_set}:{}:100",
                    facts.capture.source.source_id
                ),
            ])
        );
        projection::assert_read_models(&fixture, facts);
        projection::assert_lineage(&fixture, owner, activity, output, facts);
        import::assert_catalog_bytes(&fixture, &facts.capture);
        for scope in &facts.scopes {
            let expected = if matches!(scope.scope_kind.as_str(), "pve" | "kubernetes") {
                captures
                    .iter()
                    .map(|capture| capture.source.source_id.clone())
                    .collect()
            } else {
                vec![facts.capture.source.source_id.clone()]
            };
            assert_eq!(
                LinuxTopologyMembershipRepo::new(&fixture.connection)
                    .find_source_ids(&scope.id)
                    .unwrap(),
                expected
            );
        }
    }
    let completed = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    let counts = projection::publication_counts(&fixture);
    let repeated = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "shared-topology",
        Some(job.0.clone()),
    )
    .unwrap();
    assert!(!repeated.created);
    assert_eq!(repeated.run, completed);
    assert_eq!(projection::publication_counts(&fixture), counts);
}

#[test]
fn topology_page_limit_failure_keeps_the_published_namespace_and_file_bytes_available() {
    let fixture = Fixture::new();
    let imported = import::directory_sources(&fixture, &["bounded"]);
    assert_eq!(imported.state, RunState::Succeeded);
    let publications = import::topology_outputs(&fixture, &imported.owner);
    let (_, output, facts) = &publications[0];
    let required = serde_json::to_vec(&output.output).unwrap().len() as u64;
    let mut submission = imported.submission;
    submission.inputs = vec![StructureInputRef::Registered {
        capture: facts.capture.clone(),
    }];
    submission.analysis_profiles.clear();
    submission.goals = BTreeSet::from([StructureGoal::Inventory]);
    submission.resource_policy.page_rows = 1;
    submission.resource_policy.page_bytes = required - 1;
    let job = import::start_job(&fixture);
    let retry = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "bounded-topology",
        Some(job.0),
    )
    .unwrap();
    let owner = &retry.run.registration.owner;
    assert_eq!(import::execute(&fixture, owner), RunState::Partial);
    let activities = import::topology_activities(&fixture, owner);
    assert_eq!(activities.len(), 1);
    let activity = &activities[0].registration.activity;
    assert_eq!(activity.state, ActivityState::Failed);
    assert_eq!(
        activity.failure,
        Some(TargetFailure::ResourceLimit {
            resource: ResourceKind::Bytes,
            required,
            limit: required - 1,
        })
    );
    assert!(activity.output_receipt.is_none());
    let links: u64 = fixture
        .connection
        .query_row(
            "SELECT COUNT(*) FROM execution_evidence_links
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4",
            rusqlite::params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                activity.work_key
            ],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(links, 0);
    projection::assert_read_models(&fixture, facts);
    import::assert_catalog_bytes(&fixture, &facts.capture);
}
