use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use domain::structure::{ActivityState, RunState, TargetFailure};
use persistence_sqlite::repositories::{
    linux_import_set_repo::LinuxImportSetRepo,
    structure_receipt_repo::StructureReceiptRepo,
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};

use super::fixture::Fixture;

#[derive(Default)]
struct Revocation {
    pending: AtomicBool,
    fired: AtomicBool,
    output: Mutex<Option<(String, String)>>,
}

#[test]
fn revoked_source_keeps_successful_output_checkpoints_and_projects_independent_members() {
    let mut fixture = Fixture::evidence_set(false);
    let source = fixture
        .submission
        .import_options
        .as_ref()
        .unwrap()
        .sources
        .iter()
        .find(|source| source.import_set.as_ref().unwrap().index == 0)
        .unwrap()
        .source_id
        .clone();
    let revocation = install(&mut fixture, source.clone());
    let outcome = fixture.execute(false);
    persistence_sqlite::test_fixtures::app_services::structure::import::clear_timeline_output_observer(
        &mut fixture.runtime.connection,
    ).unwrap();
    assert!(
        revocation.fired.load(Ordering::Acquire),
        "source revocation must follow a committed timeline output: outcome={outcome:?}, pending={}, activities={:?}",
        revocation.pending.load(Ordering::Acquire),
        StructureRunRepo::new(&fixture.runtime.connection)
            .list_activities(
                &fixture.owner.key,
                &fixture.owner.attempt_id,
                RunPageRequest::default(),
            )
            .unwrap()
            .entries
            .iter()
            .map(|row| (
                &row.registration.definition["work"]["operationId"],
                &row.registration.activity.state,
                &row.registration.activity.failure,
            ))
            .collect::<Vec<_>>()
    );
    assert!(!fixture.input_root.join("a-readable.raw").exists());
    let state = outcome.unwrap();
    assert_eq!(state, RunState::Partial);
    let (work_key, receipt_id) = revocation.output.lock().unwrap().clone().unwrap();
    let original = StructureRunRepo::new(&fixture.runtime.connection)
        .get_checkpoint(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            &work_key,
            &receipt_id,
        )
        .unwrap()
        .unwrap();
    let receipt = StructureReceiptRepo::new(&fixture.runtime.connection)
        .get_for_run(&fixture.owner, &receipt_id)
        .unwrap()
        .unwrap();
    let unavailable = StructureRunRepo::new(&fixture.runtime.connection)
        .activity_unavailability(&fixture.owner.key, &fixture.owner.attempt_id, &work_key)
        .unwrap()
        .unwrap();
    let availability = StructureRunRepo::new(&fixture.runtime.connection)
        .latest_checkpoint(&fixture.owner.key, &fixture.owner.attempt_id, &work_key)
        .unwrap()
        .unwrap();
    assert_eq!(availability.payload["kind"], "activity_unavailable");
    assert_ne!(availability.checkpoint_id, receipt_id);
    assert!(matches!(
        unavailable,
        TargetFailure::Conflicted { .. } | TargetFailure::IoUnavailable
    ));
    let activities = StructureRunRepo::new(&fixture.runtime.connection)
        .list_activities(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert!(activities.next_cursor.is_none());
    let timeline = activities
        .entries
        .iter()
        .find(|row| row.registration.activity.work_key == work_key)
        .unwrap();
    assert_eq!(
        timeline.registration.activity.state,
        ActivityState::Succeeded
    );
    assert_eq!(
        timeline.registration.activity.output_receipt.as_deref(),
        Some(receipt_id.as_str())
    );
    assert!(timeline.registration.activity.failure.is_none());
    let catalog = activities
        .entries
        .iter()
        .find(|row| {
            row.registration.definition["work"]["operationId"] == "build-source-catalog"
                && row.registration.definition["subject"]["capture"]["source"]["sourceId"] == source
        })
        .unwrap();
    let catalog_failure = StructureRunRepo::new(&fixture.runtime.connection)
        .activity_unavailability(
            &fixture.owner.key,
            &fixture.owner.attempt_id,
            &catalog.registration.activity.work_key,
        )
        .unwrap()
        .unwrap();
    let outputs = fixture.saved_outputs();
    assert!(outputs.iter().any(|(kind, output)| {
        kind == "catalog" && output["capture"]["source"]["sourceId"] == source
    }));
    structure_runtime::structure_import_service::publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();
    let job = fixture.job();
    assert_eq!(job.status, "completed");
    assert!(job.partial);
    let mut expected_failures = outputs
        .iter()
        .map(|(kind, output)| {
            if kind == "catalog" {
                output["counts"]["failed"].as_u64().unwrap()
            } else {
                output["counts"]["failedInputs"].as_u64().unwrap()
            }
        })
        .sum::<u64>();
    for row in &activities.entries {
        let activity = &row.registration.activity;
        let failure = if activity.state == ActivityState::Succeeded {
            StructureRunRepo::new(&fixture.runtime.connection)
                .activity_unavailability(
                    &fixture.owner.key,
                    &fixture.owner.attempt_id,
                    &activity.work_key,
                )
                .unwrap()
        } else {
            activity.failure.clone()
        };
        if failure.is_some_and(|failure| {
            !matches!(
                failure,
                TargetFailure::RequiredDependencyFailed | TargetFailure::Cancelled { .. }
            )
        }) {
            expected_failures += 1;
        }
    }
    assert_eq!(u64::from(job.failed_count), expected_failures);
    assert!(job.failed_count > 0);
    let members = LinuxImportSetRepo::new(&fixture.runtime.connection)
        .find_members(&fixture.plan.as_ref().unwrap().import_set_id)
        .unwrap();
    assert_eq!(members.len(), 2);
    assert_eq!(members[0].import_state, "failed");
    assert_eq!(
        serde_json::from_str::<TargetFailure>(members[0].last_error.as_deref().unwrap()).unwrap(),
        catalog_failure
    );
    assert_eq!(members[1].import_state, "ready");
    assert_eq!(
        StructureRunRepo::new(&fixture.runtime.connection)
            .get_checkpoint(
                &fixture.owner.key,
                &fixture.owner.attempt_id,
                &work_key,
                &receipt_id
            )
            .unwrap(),
        Some(original)
    );
    assert_eq!(
        StructureReceiptRepo::new(&fixture.runtime.connection)
            .get_for_run(&fixture.owner, &receipt_id)
            .unwrap(),
        Some(receipt)
    );
}

fn install(fixture: &mut Fixture, source: String) -> Arc<Revocation> {
    let revocation = Arc::new(Revocation::default());
    let output = revocation.clone();
    let observed = revocation.clone();
    let case_id = fixture.runtime.case_id.0.clone();
    let input = fixture.input_root.join("a-readable.raw");
    persistence_sqlite::test_fixtures::app_services::structure::import::observe_committed_timeline_output(
        &mut fixture.runtime.connection, &source.clone(),
        move |work_key, receipt| {
            let mut recorded = output.output.lock().unwrap();
            assert!(recorded.is_none());
            *recorded = Some((work_key, receipt));
            output.pending.store(true, Ordering::Release);
        },
        move || {
            if observed.pending.swap(false, Ordering::AcqRel) {
                assert!(!observed.fired.swap(true, Ordering::AcqRel));
                std::fs::remove_file(&input).unwrap();
                source_kernel::source_runtime::invalidate_source(&case_id, &source);
            }
        },
    ).unwrap();
    revocation
}
