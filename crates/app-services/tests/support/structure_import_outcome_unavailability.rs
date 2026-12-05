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
use rusqlite::{functions::FunctionFlags, hooks::Wal};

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
    fixture
        .runtime
        .connection
        .wal_hook(None::<fn(&mut Wal, i32) -> rusqlite::Result<()>>)
        .unwrap();
    fixture
        .runtime
        .connection
        .execute_batch("DROP TRIGGER revoke_published_timeline")
        .unwrap();
    fixture
        .runtime
        .connection
        .remove_function("queue_outcome_source_revocation", 3)
        .unwrap();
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
    let runs = StructureRunRepo::new(&fixture.runtime.connection);
    let (work_key, receipt_id) = revocation.output.lock().unwrap().clone().unwrap();
    let original = runs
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
    let unavailable = runs
        .activity_unavailability(&fixture.owner.key, &fixture.owner.attempt_id, &work_key)
        .unwrap()
        .unwrap();
    let availability = runs
        .latest_checkpoint(&fixture.owner.key, &fixture.owner.attempt_id, &work_key)
        .unwrap()
        .unwrap();
    assert_eq!(availability.payload["kind"], "activity_unavailable");
    assert_ne!(availability.checkpoint_id, receipt_id);
    assert!(matches!(
        unavailable,
        TargetFailure::Conflicted { .. } | TargetFailure::IoUnavailable
    ));
    let activities = runs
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
    let catalog_failure = runs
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
        &fixture.runtime.connection,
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
            runs.activity_unavailability(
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
        runs.get_checkpoint(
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
    let selected = source.clone();
    fixture
        .runtime
        .connection
        .create_scalar_function(
            "queue_outcome_source_revocation",
            3,
            FunctionFlags::SQLITE_UTF8,
            move |context| {
                if context.get::<String>(2)? == selected {
                    let mut recorded = output.output.lock().unwrap();
                    assert!(recorded.is_none());
                    *recorded = Some((context.get(0)?, context.get(1)?));
                    output.pending.store(true, Ordering::Release);
                }
                Ok(0i64)
            },
        )
        .unwrap();
    fixture
        .runtime
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER revoke_published_timeline
         AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded'
         BEGIN
           SELECT queue_outcome_source_revocation(
                NEW.work_key, NEW.output_receipt,
                json_extract(definition.definition_json,'$.subject.capture.source.sourceId'))
           FROM structure_run_activity_links AS link
           JOIN structure_run_activity_definitions AS definition
             ON definition.case_id=link.case_id AND definition.run_id=link.run_id
                AND definition.work_key=link.work_key
           WHERE link.case_id=NEW.case_id AND link.activity_run_id=NEW.run_id
              AND link.work_key=NEW.work_key
              AND json_extract(definition.definition_json,'$.work.adapterId')='native-processing'
              AND json_extract(definition.definition_json,'$.work.operationId')='process-timeline';
         END;",
        )
        .unwrap();
    let observed = revocation.clone();
    let case_id = fixture.runtime.case_id.0.clone();
    let input = fixture.input_root.join("a-readable.raw");
    fixture
        .runtime
        .connection
        .wal_hook(Some(move |_: &mut Wal, _| {
            if observed.pending.swap(false, Ordering::AcqRel) {
                assert!(!observed.fired.swap(true, Ordering::AcqRel));
                std::fs::remove_file(&input).unwrap();
                source_kernel::source_runtime::invalidate_source(&case_id, &source);
            }
            Ok(())
        }))
        .unwrap();
    revocation
}
