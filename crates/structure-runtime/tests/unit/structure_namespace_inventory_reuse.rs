use std::collections::BTreeSet;

use domain::structure::{ActivityState, RunOwner, RunState, StructureGoal, StructureSubmission};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;

use crate::structure_runtime::{
    native_catalog::{published_source_seed, register_published_catalog},
    run, source_scope_id, ExecutableRegistry, NativeActivityResult, RuntimeStart,
};

use super::catalog_fixture::Fixture;

#[test]
fn interrupted_inventory_reuses_confirmed_activity_before_the_run_report_is_committed() {
    let mut fixture = Fixture::new();
    let input = fixture.observed_directory_with_files(
        "inventory-reuse",
        &[
            ("first.txt", b"first evidence"),
            ("second.txt", b"second evidence"),
        ],
    );
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::Inventory, StructureGoal::Analyze]);
    request.analysis_profiles = BTreeSet::from(["native-timeline".into()]);
    let owner = fixture.running(&request, "inventory-reuse");
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seed = published_source_seed(&fixture.connection, &input.capture, &scope).unwrap();
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            submission: &submission,
            registry: &registry,
            owner: &owner,
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    let (key, namespace) = report
        .native_results
        .iter()
        .find_map(|(key, native)| match native {
            NativeActivityResult::Namespace(result) => Some((key, result)),
            _ => None,
        })
        .unwrap();
    let next = {
        let repository = StructureRunRepo::new(&fixture.connection);
        let activity = repository
            .get_activity(&owner.key, &owner.attempt_id, key)
            .unwrap()
            .unwrap();
        assert_eq!(
            activity.registration.activity.state,
            ActivityState::Succeeded
        );
        let target_id = namespace.target.identity().unwrap();
        assert!(repository
            .get_target(&owner.key, &owner.attempt_id, &target_id)
            .unwrap()
            .is_none());
        repository
            .transition(&owner, RunState::Running, RunState::Interrupted)
            .unwrap();
        let next = RunOwner {
            key: owner.key.clone(),
            attempt_id: "inventory-reuse-next".into(),
            owner_id: "inventory-reuse-next-owner".into(),
        };
        repository
            .retry(&owner, RunState::Interrupted, &next)
            .unwrap();
        repository
            .transition(&next, RunState::Queued, RunState::Running)
            .unwrap();
        assert!(repository
            .has_published_inventory(
                &next,
                key,
                &activity.registration.activity.definition_sha256,
                &target_id,
                &input.capture.source,
            )
            .unwrap());
        assert!(!repository
            .has_published_inventory(
                &next,
                key,
                &"0".repeat(64),
                &target_id,
                &input.capture.source
            )
            .unwrap());
        next
    };
    let seed = published_source_seed(&fixture.connection, &input.capture, &scope).unwrap();
    let resumed = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            submission: &submission,
            registry: &registry,
            owner: &next,
            cancel: &fixture.cancel,
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert!(resumed
        .native_results
        .values()
        .all(|native| !matches!(native, NativeActivityResult::Namespace(_))));
    assert!(!StructureRunRepo::new(&fixture.connection)
        .list_activities(&next.key, &next.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .iter()
        .any(|entry| entry.registration.activity.work_key == *key));
}
