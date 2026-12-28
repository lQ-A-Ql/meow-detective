use crate::{fixture, runs};

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    process::Command,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity, ActivityState, ByteRange, RunOwner, RunState, StructureGoal,
    StructureRequest, StructureSubmission, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use serde::{Deserialize, Serialize};
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeStart,
};

#[path = "structure_runtime_window/recovery.rs"]
mod recovery;
#[path = "structure_runtime_window/timing.rs"]
mod timing;

#[test]
fn actual_ranges_continue_across_the_resident_activity_window() {
    verify_window(129, 16, false);
}

#[test]
fn more_than_4096_completed_activities_keep_a_bounded_resident_window_and_exact_receipts() {
    verify_window(2049, 16, false);
}

#[test]
fn process_exit_after_4097_committed_activities_resumes_the_remaining_actual_work() {
    verify_window(2049, 16, true);
}

#[test]
fn one_activity_slot_completes_real_parent_reads_and_their_successors() {
    verify_window(3, 1, false);
}

#[derive(Serialize, Deserialize)]
struct WindowScenario {
    root: PathBuf,
    request: StructureRequest,
    owner: RunOwner,
}

fn verify_window(count: usize, limit: usize, interrupt: bool) {
    let started = std::time::Instant::now();
    let mut fixture = fixture::Fixture::new();
    fixture.root.disable_cleanup(true);
    let bytes = (0..count)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    let capture = fixture.source("paged-runtime", &bytes);
    let mut request = fixture.request(vec![capture.clone()]);
    let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
    request.goals = [StructureGoal::RangeRead].into_iter().collect();
    request.targets = (0..count)
        .map(|offset| TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(offset as u64, 1).unwrap(),
        })
        .collect();
    request.resource_policy.active_work_items = limit as u32;
    request.resource_policy.page_rows = (limit as u32).min(4);
    request.resource_policy.deadline_unix_ms =
        Some((chrono::Utc::now().timestamp_millis() + 1_800_000) as u64);
    let mut registration = runs::registration(&request, "paged-runtime", "attempt", "owner");
    let job = persistence_sqlite::repositories::JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Paged runtime acceptance")
        .unwrap();
    registration.job_id = Some(job.0);
    let repository = StructureRunRepo::new(&fixture.connection);
    repository.create(&registration).unwrap();
    let owner = registration.owner;
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let registry = registered_registry().unwrap();
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let setup = started.elapsed();
    let saved_receipts = if interrupt {
        let scenario = fixture.root.path().join("window-scenario.json");
        std::fs::write(
            &scenario,
            serde_json::to_vec(&WindowScenario {
                root: fixture.root.path().to_owned(),
                request: request.clone(),
                owner: owner.clone(),
            })
            .unwrap(),
        )
        .unwrap();
        let source_ownership =
            persistence_source::runtime::close_case_source_stores(fixture.root.path())
                .unwrap()
                .expect("the parent must release every source before the child starts");
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "structure_runtime_window::interrupt_window_during_the_4098th_success_transaction",
                "--ignored",
                "--nocapture",
            ])
            .env("FORENSICS_WINDOW_SCENARIO", &scenario)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        drop(source_ownership);
        let saved =
            persistence_sqlite::test_fixtures::succeeded_activity_receipts(&fixture.connection)
                .unwrap();
        assert_eq!(saved.len(), 4097);
        saved
    } else {
        BTreeMap::new()
    };
    let execution = std::time::Instant::now();
    let profile = timing::WindowProfile::new();
    let outcome = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            submission: &submission,
            registry: &registry,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    );
    let run_time = execution.elapsed();
    profile.finish(if interrupt { "resume" } else { "execute" });
    let checking = std::time::Instant::now();
    let report = match outcome {
        Ok(report) => report,
        Err(error) => {
            let retained = fixture.root.keep();
            panic!(
                "runtime failed with {error:?}, retained case {}",
                retained.display()
            );
        }
    };
    assert_eq!(report.activity_count, (count * 2) as u64);
    assert_eq!(report.failed_activity_count, 0);
    println!(
        "R14 activities={} targets={} interrupted={} window={:?}",
        report.activity_count, count, interrupt, report.resident_window
    );
    assert!(report.resident_window.peak_activities <= limit);
    assert!(report.resident_window.peak_capabilities <= limit + 1);
    assert!(report.resident_window.peak_proofs <= limit * 3);
    assert!(report.resident_window.retained_receipts <= limit);
    assert!(report.resident_window.peak_receipts <= limit as u64);
    assert!(report.resident_window.retained_publication_guards <= 1);
    assert!(report.activities.len() <= limit);
    assert!(report.read_plans.len() <= limit);
    assert_eq!(report.target_results.len(), count);
    assert!(report
        .target_results
        .iter()
        .all(|target| target.status == TargetStatus::Verified));
    assert_eq!(report.goal_results.len(), count);
    assert!(report.goals_complete());
    let repository = StructureRunRepo::new(&fixture.connection);
    let mut cursor = None;
    let mut seen = BTreeSet::new();
    let mut read_receipts = BTreeSet::new();
    loop {
        let page = repository
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 4,
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(page.entries.len() <= 4);
        for entry in page.entries {
            let activity = entry.registration.activity;
            assert_eq!(activity.state, ActivityState::Succeeded);
            assert!(seen.insert(activity.work_key.clone()));
            let receipt_id = activity.output_receipt.unwrap();
            if let Some(saved) = saved_receipts.get(&activity.work_key) {
                assert_eq!(&receipt_id, saved);
            }
            let checkpoint = repository
                .get_checkpoint(
                    &owner.key,
                    &owner.attempt_id,
                    &activity.work_key,
                    &receipt_id,
                )
                .unwrap()
                .unwrap();
            if entry.registration.definition["work"]["operationId"] == "verify-captured-range" {
                read_receipts.insert(receipt_id.clone());
                let stored = persistence_sqlite::repositories::StructureReceiptRepo::new(
                    &fixture.connection,
                )
                .get_for_run(&owner, &receipt_id)
                .unwrap()
                .unwrap();
                let persistence_sqlite::repositories::StoredStructureReceipt::Range(receipt) =
                    stored
                else {
                    panic!("the actual range must retain its byte receipt");
                };
                let range = receipt.ranges.ranges()[0];
                assert_eq!(receipt.bytes_verified, 1);
                assert_eq!(
                    receipt.output_sha256,
                    infrastructure::hashing::sha256_bytes(
                        &bytes[range.start() as usize..range.end() as usize]
                    )
                );
                let capability = checkpoint.payload["capabilities"]
                    .as_array()
                    .unwrap()
                    .first()
                    .unwrap();
                let producer = repository
                    .capability_producer(
                        &owner.key,
                        &owner.attempt_id,
                        capability["capability"]["id"].as_str().unwrap(),
                    )
                    .unwrap()
                    .unwrap();
                assert_eq!(producer.work_key, activity.work_key);
                assert_eq!(producer.checkpoint_id, receipt_id);
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), count * 2);
    assert_eq!(read_receipts.len(), count);
    let page_stores = std::fs::read_dir(
        fixture
            .root
            .path()
            .join("sources")
            .join(&capture.source.source_id)
            .join("analysis-results"),
    )
    .unwrap()
    .map(|entry| entry.unwrap())
    .filter(|entry| entry.file_type().unwrap().is_dir())
    .map(|entry| entry.file_name())
    .collect::<Vec<_>>();
    let attempt = domain::structure::StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    };
    assert_eq!(
        page_stores,
        [std::ffi::OsString::from(
            attempt.publication_store_id().unwrap()
        )]
    );
    let targets = request
        .targets
        .iter()
        .map(|target| target.identity().unwrap())
        .collect::<BTreeSet<_>>();
    let sources = repository.target_input_sources(&owner, &targets).unwrap();
    assert_eq!(sources.len(), count);
    let expected = BTreeSet::from([capture.source.source_id.clone()]);
    for target in targets {
        assert_eq!(sources[&target], expected);
    }
    let verification = checking.elapsed();
    let retry = std::time::Instant::now();
    if count * 2 > 4096 {
        retry_selected_after_large_history(&mut fixture, &request, &owner);
    }
    println!("window phases setup={setup:?} interrupted_process_and_receipts={:?} run={run_time:?} verification={verification:?} selective_retry={:?}", execution.duration_since(started) - setup, retry.elapsed());
    fixture.root.disable_cleanup(false);
}

fn retry_selected_after_large_history(
    fixture: &mut fixture::Fixture,
    request: &StructureRequest,
    previous: &RunOwner,
) {
    use persistence_sqlite::repositories::RunControlScope;
    use persistence_sqlite::repositories::StructureRunControlRepo;

    StructureRunRepo::new(&fixture.connection)
        .transition(previous, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        attempt_id: "retry-one-target".into(),
        owner_id: "retry-owner".into(),
        ..previous.clone()
    };
    let target = request.targets.last().unwrap().identity().unwrap();
    StructureRunControlRepo::new(&fixture.connection)
        .retry(
            previous,
            RunState::Interrupted,
            &next,
            &RunControlScope::Targets {
                target_ids: BTreeSet::from([target.clone()]),
            },
            "large-history-selection",
        )
        .unwrap();
    StructureRunRepo::new(&fixture.connection)
        .transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    let registry = registered_registry().unwrap();
    let seed = registered_source_seed(
        &fixture.connection,
        &request.source_scope[0],
        &source_scope_id(request).unwrap(),
    )
    .unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request,
            submission: &StructureSubmission::from_registered(request).unwrap(),
            registry: &registry,
            owner: &next,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(report.activity_count, 2);
    assert_eq!(report.failed_activity_count, 0);
    assert!(report.goals_complete());
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].target_id, target);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert_eq!(
        StructureRunControlRepo::new(&fixture.connection)
            .attempt_selection(&next)
            .unwrap()
            .unwrap()
            .work_keys
            .len(),
        2
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .activity_counts(previous)
            .unwrap(),
        (4098, 0)
    );
}

#[test]
#[ignore = "launched by the large window process recovery acceptance case"]
fn interrupt_window_during_the_4098th_success_transaction() {
    let path = PathBuf::from(std::env::var_os("FORENSICS_WINDOW_SCENARIO").unwrap());
    let scenario: WindowScenario = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.root.join("app.db")).unwrap();
    let profile = timing::WindowProfile::new();
    persistence_sqlite::test_fixtures::exit_on_window_success(
        &connection,
        4098,
        73,
        profile.before_exit(),
    )
    .unwrap();
    let seed = registered_source_seed(
        &connection,
        &scenario.request.source_scope[0],
        &source_scope_id(&scenario.request).unwrap(),
    )
    .unwrap();
    let registry = registered_registry().unwrap();
    run(
        RuntimeStart {
            connection: &mut connection,
            case_root: &scenario.root,
            request: &scenario.request,
            submission: &StructureSubmission::from_registered(&scenario.request).unwrap(),
            registry: &registry,
            owner: &scenario.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    panic!("the process must exit during its 4098th success transaction");
}
use crate::runtime_report_test_ext::RuntimeReportTestExt;
