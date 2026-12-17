#[path = "support/structure_runtime_fixture.rs"]
mod fixture;

use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, ByteRange, RunState, StructureGoal, StructureSubmission, TargetSelector,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::runs::cancel_source_runs;
use structure_runtime::runs::recover_case_runs;
use structure_runtime::runs::submit_structure_run;

#[test]
fn recovery_visits_all_pending_runs_across_multiple_pages_and_is_idempotent() {
    let mut fixture = fixture::Fixture::new();
    let capture = fixture.source("recovery-pages", b"actual recovery evidence");
    let submission = StructureSubmission::from_registered(&fixture.request(vec![capture])).unwrap();
    let mut owners = Vec::new();
    for index in 0..257 {
        let job = JobRepo::new(&fixture.connection)
            .create(&fixture.case_id.0, "Recovery page")
            .unwrap();
        let run = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            &format!("recovery-{index}"),
            Some(job.0.clone()),
        )
        .unwrap()
        .run;
        owners.push((run.registration.owner, job));
    }

    assert_eq!(
        recover_case_runs(
            &mut fixture.connection,
            fixture.root.path(),
            &fixture.case_id.0,
        )
        .unwrap(),
        257
    );
    let runs = StructureRunRepo::new(&fixture.connection);
    let lifecycle = StructureLifecycleRepo::new(&fixture.connection);
    for (owner, job) in owners {
        assert_eq!(
            runs.get(&owner.key).unwrap().unwrap().state,
            RunState::Interrupted
        );
        assert_eq!(
            JobRepo::new(&fixture.connection)
                .find_by_id(&job)
                .unwrap()
                .unwrap()
                .status,
            "failed"
        );
        assert_eq!(
            lifecycle.get_publication(&owner).unwrap().unwrap().status,
            "published"
        );
    }
    assert_eq!(
        recover_case_runs(
            &mut fixture.connection,
            fixture.root.path(),
            &fixture.case_id.0,
        )
        .unwrap(),
        0
    );
}

#[test]
fn source_retirement_cancels_only_runs_bound_to_that_registered_source() {
    let mut fixture = fixture::Fixture::new();
    let retired = fixture.source("retired-source", b"retired source bytes");
    let independent = fixture.source("independent-source", b"independent source bytes");
    let mut owners = Vec::new();
    for capture in [retired.clone(), independent] {
        let submission =
            StructureSubmission::from_registered(&fixture.request(vec![capture])).unwrap();
        let job = JobRepo::new(&fixture.connection)
            .create(&fixture.case_id.0, "Source retirement")
            .unwrap();
        let owner = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            &job.0,
            Some(job.0.clone()),
        )
        .unwrap()
        .run
        .registration
        .owner;
        owners.push((owner, job));
    }
    assert_eq!(
        cancel_source_runs(
            &mut fixture.connection,
            fixture.root.path(),
            &fixture.case_id.0,
            &retired.source.source_id,
        )
        .unwrap(),
        1
    );
    let runs = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        runs.get(&owners[0].0.key).unwrap().unwrap().state,
        RunState::Cancelled
    );
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&owners[0].1)
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert_eq!(
        runs.get(&owners[1].0.key).unwrap().unwrap().state,
        RunState::Queued
    );
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&owners[1].1)
            .unwrap()
            .unwrap()
            .status,
        "pending"
    );
}

#[test]
fn recovery_preserves_partial_target_cancellation_and_distinguishes_run_cancellation() {
    let mut fixture = fixture::Fixture::new();
    let capture = fixture.source("cancel-recovery", b"two independent target ranges");
    let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
    let mut request = fixture.request(vec![capture]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    request.targets = [0, 4]
        .into_iter()
        .map(|start| TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(start, 4).unwrap(),
        })
        .collect();
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let first = request.targets[0].identity().unwrap();
    for state in [RunState::Queued, RunState::Running] {
        for scope in [
            RunControlScope::Targets {
                target_ids: BTreeSet::from([first.clone()]),
            },
            RunControlScope::Run,
        ] {
            let job = JobRepo::new(&fixture.connection)
                .create(&fixture.case_id.0, "Cancellation recovery")
                .unwrap();
            let owner = submit_structure_run(
                &fixture.connection,
                &fixture.case_id,
                &submission,
                &job.0,
                Some(job.0.clone()),
            )
            .unwrap()
            .run
            .registration
            .owner;
            if state == RunState::Running {
                StructureRunRepo::new(&fixture.connection)
                    .transition(&owner, RunState::Queued, state)
                    .unwrap();
            }
            StructureRunControlRepo::new(&fixture.connection)
                .cancel(&owner, &scope)
                .unwrap();
            assert_eq!(
                recover_case_runs(
                    &mut fixture.connection,
                    fixture.root.path(),
                    &fixture.case_id.0,
                )
                .unwrap(),
                1
            );
            let expected = if scope == RunControlScope::Run {
                RunState::Cancelled
            } else {
                RunState::Interrupted
            };
            assert_eq!(
                StructureRunRepo::new(&fixture.connection)
                    .get(&owner.key)
                    .unwrap()
                    .unwrap()
                    .state,
                expected
            );
            assert_eq!(
                StructureRunControlRepo::new(&fixture.connection)
                    .snapshot(&owner)
                    .unwrap()
                    .cancellation,
                Some(scope.clone())
            );
            let job_record = JobRepo::new(&fixture.connection)
                .find_by_id(&job)
                .unwrap()
                .unwrap();
            assert_eq!(
                job_record.status,
                if scope == RunControlScope::Run {
                    "cancelled"
                } else {
                    "failed"
                }
            );
            if state == RunState::Queued && scope == RunControlScope::Run {
                assert!(StructureLifecycleRepo::new(&fixture.connection)
                    .get_publication(&owner)
                    .unwrap()
                    .is_none());
            }
            assert_eq!(
                recover_case_runs(
                    &mut fixture.connection,
                    fixture.root.path(),
                    &fixture.case_id.0,
                )
                .unwrap(),
                0,
                "second recovery repeated {state:?} / {scope:?}"
            );
        }
    }
}
