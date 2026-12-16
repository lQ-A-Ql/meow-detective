#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::structure::{
    ActivityState, ByteRange, RunState, StructureSubmission, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use fixture::Fixture;

#[test]
fn one_actual_raw_source_completes_129_ranges_and_persists_all_runtime_activities() {
    let mut fixture = Fixture::new();
    let capture = fixture.source("many-ranges", &[7; 1024]);
    let mut request = fixture.request(vec![capture.clone()]);
    request.resource_policy.active_work_items = 512;
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets = (0..129)
        .map(|ordinal| TargetSelector::Block {
            view_id: seed.capability.view_id.clone(),
            range: ByteRange::new(ordinal, 1).unwrap(),
        })
        .collect();
    let expected = request
        .targets
        .iter()
        .map(|target| target.identity().unwrap())
        .collect::<BTreeSet<_>>();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "129-actual-raw-ranges",
        None,
    )
    .unwrap();
    let owner = &creation.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let repository = StructureRunRepo::new(&fixture.connection);
    let page = repository
        .list_targets(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 512,
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    assert!(page.next_cursor.is_none());
    assert_eq!(
        page.entries
            .iter()
            .map(|target| target.target_id.clone())
            .collect::<BTreeSet<_>>(),
        expected
    );
    assert!(page.entries.iter().all(|target| {
        target.status == TargetStatus::Verified
            && target.coverage.is_complete().unwrap()
            && target.evidence_ids.len() == 1
    }));
    let activities = repository
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 512,
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    assert_eq!(activities.entries.len(), 258);
    assert!(activities.next_cursor.is_none());
    assert!(activities.entries.iter().all(|entry| {
        entry.registration.activity.state == ActivityState::Succeeded
            && entry.registration.activity.output_receipt.is_some()
    }));
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Succeeded
    );
}
