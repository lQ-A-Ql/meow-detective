use crate::{fixture, runs};
#[path = "../support/target_control_runtime.rs"]
mod observed;

use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use domain::structure::{
    canonical_identity, ActivityState, ByteRange, RunOwner, RunState, StructureRequest,
    TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::{
    registered_source_seed, run, source_scope_id, ExecutableRegistry, RuntimeReport, RuntimeStart,
};

use fixture::Fixture;

fn request(fixture: &Fixture) -> StructureRequest {
    let capture = fixture.source(
        "controlled",
        &(0..4096).map(|n| (n % 251) as u8).collect::<Vec<_>>(),
    );
    let independent = fixture.source("unselected", b"independent source range");
    let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
    let mut request = fixture.request(vec![capture, independent.clone()]);
    request.targets = vec![
        TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(0, 2048).unwrap(),
        },
        TargetSelector::Block {
            view_id: view,
            range: ByteRange::new(2048, 2048).unwrap(),
        },
        TargetSelector::Block {
            view_id: canonical_identity("registered-source-view-v1", &independent).unwrap(),
            range: ByteRange::new(0, 24).unwrap(),
        },
    ];
    request
}

fn execute(
    fixture: &mut Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
    registry: &ExecutableRegistry,
    cancel: &Arc<AtomicBool>,
) -> RuntimeReport {
    let scope = source_scope_id(request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request,
            registry,
            owner,
            submission: &domain::structure::StructureSubmission::from_registered(request).unwrap(),
            cancel,
        },
        seeds,
        vec![],
    )
    .unwrap()
}

fn running(fixture: &Fixture, request: &StructureRequest) -> RunOwner {
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "target control")
        .unwrap();
    let mut registration = runs::registration(request, "controlled-run", "first", "first-owner");
    registration.job_id = Some(job.0);
    let repository = StructureRunRepo::new(&fixture.connection);
    let owner = repository
        .create(&registration)
        .unwrap()
        .run
        .registration
        .owner;
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    owner
}

#[test]
fn actual_runtime_cancels_one_target_and_preserves_the_other_native_range_proofs() {
    let mut fixture = Fixture::new();
    let request = request(&fixture);
    let owner = running(&fixture, &request);
    let selected = request.targets[0].identity().unwrap();
    let (started, ready) = std::sync::mpsc::sync_channel(0);
    let (resume, released) = std::sync::mpsc::sync_channel(0);
    let executed = Arc::new(Mutex::new(vec![]));
    let registry = observed::registry(
        Some(Arc::new(observed::NativeGate::new(
            selected.clone(),
            started,
            released,
        ))),
        executed,
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let path = fixture.root.path().join("app.db");
    let report = std::thread::scope(|threads| {
        let writer_owner = owner.clone();
        let writer_target = selected.clone();
        threads.spawn(move || {
            ready
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            let connection = persistence_sqlite::CaseWriteSession::open_existing(&path).unwrap();
            StructureRunControlRepo::new(&connection)
                .cancel(
                    &writer_owner,
                    &RunControlScope::Targets {
                        target_ids: BTreeSet::from([writer_target]),
                    },
                )
                .unwrap();
            resume.send(()).unwrap();
        });
        execute(&mut fixture, &request, &owner, &registry, &cancel)
    });
    assert!(!cancel.load(Ordering::Acquire));
    assert_eq!(report.target_results.len(), 3);
    assert_eq!(
        report
            .target_results
            .iter()
            .find(|result| result.target_id == selected)
            .unwrap()
            .status,
        TargetStatus::Cancelled
    );
    let receipts = StructureReceiptRepo::new(&fixture.connection);
    for result in report
        .target_results
        .iter()
        .filter(|result| result.target_id != selected)
    {
        assert_eq!(result.status, TargetStatus::Verified);
        for receipt in &result.evidence_ids {
            assert!(receipts.get_for_run(&owner, receipt).unwrap().is_some());
        }
    }
    assert!(report.unavailable_activities.is_empty());
    assert!(report
        .activities
        .iter()
        .any(|activity| activity.target_id == selected
            && activity.state == ActivityState::Cancelled
            && activity.output_receipt.is_none()));
}

#[test]
fn actual_runtime_retry_executes_only_the_selected_range_and_its_real_completion_dependency() {
    let mut fixture = Fixture::new();
    let request = request(&fixture);
    let previous = running(&fixture, &request);
    let target = request.targets[0].identity().unwrap();
    StructureRunControlRepo::new(&fixture.connection)
        .cancel(
            &previous,
            &RunControlScope::Targets {
                target_ids: BTreeSet::from([target.clone()]),
            },
        )
        .unwrap();
    let executed = Arc::new(Mutex::new(vec![]));
    let registry = observed::registry(None, executed.clone());
    let first = execute(
        &mut fixture,
        &request,
        &previous,
        &registry,
        &Arc::default(),
    );
    for result in &first.target_results {
        StructureRunRepo::new(&fixture.connection)
            .record_target(&previous, result)
            .unwrap();
    }
    StructureRunRepo::new(&fixture.connection)
        .transition(&previous, RunState::Running, RunState::Partial)
        .unwrap();
    let next = RunOwner {
        attempt_id: "second".into(),
        owner_id: "second-owner".into(),
        ..previous.clone()
    };
    StructureRunControlRepo::new(&fixture.connection)
        .retry(
            &previous,
            RunState::Partial,
            &next,
            &RunControlScope::Targets {
                target_ids: BTreeSet::from([target.clone()]),
            },
            "one-range",
        )
        .unwrap();
    StructureRunRepo::new(&fixture.connection)
        .transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    executed.lock().unwrap().clear();
    let second = execute(&mut fixture, &request, &next, &registry, &Arc::default());
    let selection = StructureRunControlRepo::new(&fixture.connection)
        .attempt_selection(&next)
        .unwrap()
        .unwrap();
    assert_eq!(selection.target_ids, BTreeSet::from([target.clone()]));
    assert_eq!(
        selection.input_source_ids,
        BTreeSet::from(["controlled".into()])
    );
    assert_eq!(
        selection.work_keys,
        second
            .activities
            .iter()
            .map(|activity| activity.work_key.clone())
            .collect()
    );
    assert_eq!(second.activities.len(), 2);
    assert!(
        second
            .activities
            .iter()
            .all(|activity| activity.target_id == target
                && activity.state == ActivityState::Succeeded)
    );
    assert_eq!(second.target_results.len(), 1);
    assert_eq!(second.target_results[0].target_id, target);
    assert_eq!(second.target_results[0].status, TargetStatus::Verified);
    let executed = executed.lock().unwrap();
    assert_eq!(executed.len(), 2);
    assert!(executed
        .iter()
        .all(|(attempt, id, _)| attempt == "second" && id == &target));
    assert_eq!(
        executed
            .iter()
            .map(|(_, _, operation)| operation.as_str())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["verify-captured-range", "complete-block-target"])
    );
    let retained = StructureRunRepo::new(&fixture.connection)
        .get_target(
            &previous.key,
            &previous.attempt_id,
            &request.targets[1].identity().unwrap(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(retained.status, TargetStatus::Verified);
}
