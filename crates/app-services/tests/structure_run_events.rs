#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

use domain::structure::{ByteRange, RunState, StructureGoal, StructureSubmission, TargetSelector};
use domain::structure_query::{RunSignal, RunSignalScope};
use import_core::processing::NativeProcessingProgress;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::runs::execute_and_publish;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::read_structure_run_event_page;
use structure_runtime::runs::structure_run_snapshot_signal;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunEventError;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::registered_source_seed;
use structure_runtime::structure_runtime::source_scope_id;

#[derive(Default)]
struct Recorded(Mutex<Vec<RunSignal>>);

impl NativeProcessingProgress for Recorded {
    fn run_changed(&self, signal: &RunSignal) {
        self.0.lock().unwrap().push(signal.clone());
    }
    fn analysis(&self, _: domain::analysis_query::AnalysisExtractionProgressDto) {}
    fn timeline(&self, _: &str, _: &str, _: domain::import::TimelineWork, _: u64, _: Option<u64>) {}
}

#[test]
fn actual_raw_run_emits_committed_activity_and_target_sequences_and_reconnects() {
    let mut fixture = fixture::Fixture::new();
    let capture = fixture.source("event-source", &b"actual RAW event proof".repeat(16));
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    let scope = source_scope_id(&request).unwrap();
    let seed = registered_source_seed(&fixture.connection, &capture, &scope).unwrap();
    let view = seed.capability.view_id;
    request.targets = (0..17)
        .map(|index| TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(index * 8, 8).unwrap(),
        })
        .collect();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Observed range read")
        .unwrap();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "run-event-read",
        Some(job.0),
    )
    .unwrap();
    let owner = &creation.run.registration.owner;
    let observed = Arc::new(Recorded::default());
    let capabilities = app_services::import::StructureRunCapabilityPort::ordinary()
        .with_processing_progress(observed.clone());
    let state = execute_and_publish(
        StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &capabilities,
        },
        None,
        || {},
    )
    .unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    let current = repository.get(&owner.key).unwrap().unwrap();
    assert_eq!(
        state,
        RunState::Succeeded,
        "{:?}; {:?}",
        repository
            .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap(),
        repository
            .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap(),
    );
    let recorded = observed.0.lock().unwrap();
    assert!(recorded
        .windows(2)
        .all(|pair| { pair[0].sequence < pair[1].sequence }));
    assert_eq!(recorded.last().unwrap().sequence, current.event_sequence);
    assert!(recorded
        .iter()
        .any(|signal| matches!(signal.scope, RunSignalScope::Target { .. })));
    let activities = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    for signal in recorded.iter() {
        signal.validate().unwrap();
        assert_eq!(signal.case_id, fixture.case_id.0);
        assert_eq!(signal.run_id, owner.key.run_id);
        assert_eq!(signal.attempt_id, owner.attempt_id);
        if let RunSignalScope::Activity {
            work_key,
            subject_id,
            ..
        } = &signal.scope
        {
            let actual = activities
                .entries
                .iter()
                .find(|activity| activity.registration.activity.work_key == *work_key)
                .unwrap();
            assert_eq!(*subject_id, actual.registration.activity.target_id);
        }
    }
    let mut after = 0;
    let mut pages = 0;
    loop {
        let page =
            read_structure_run_event_page(&fixture.connection, &fixture.case_id, owner, after)
                .unwrap();
        assert!(page.signals.len() <= 128);
        assert_eq!(page.high_water, current.event_sequence);
        assert!(page.last_sequence > after);
        after = page.last_sequence;
        pages += 1;
        if !page.has_more {
            break;
        }
    }
    assert!(pages > 1);
    assert_eq!(after, current.event_sequence);
    let restored =
        structure_run_snapshot_signal(&fixture.connection, &fixture.case_id, owner).unwrap();
    assert_eq!(restored.sequence, current.event_sequence);
    let tail = read_structure_run_event_page(
        &fixture.connection,
        &fixture.case_id,
        owner,
        current.event_sequence,
    )
    .unwrap();
    assert!(tail.signals.is_empty());
    assert!(!tail.has_more);
    assert!(matches!(
        read_structure_run_event_page(
            &fixture.connection,
            &domain::CaseId("foreign".into()),
            owner,
            0
        ),
        Err(StructureRunEventError::Ownership)
    ));
}

#[test]
fn control_start_and_queued_cancellation_observe_their_published_attempt() {
    use std::time::Duration;

    use app_services::import::StructureRunCapabilityPort;
    use domain::structure_query::{CancelRunRequest, PlanRunRequest, RunRequest, RunScope};
    use source_kernel::source_db::ActiveCase;
    use source_kernel::task_runtime::TaskManager;
    use structure_runtime::runs::StructureRunControlService;

    for cancelled in [false, true] {
        let fixture = fixture::Fixture::new();
        let capture = fixture.source("controlled-events", b"actual controlled event bytes");
        let request = fixture.request(vec![capture]);
        let active = ActiveCase::new(
            domain::CaseMeta {
                id: fixture.case_id.clone(),
                name: "Run events".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: chrono::Utc::now(),
                updated_at: chrono::Utc::now(),
            },
            fixture.root.path().into(),
            persistence_sqlite::CaseWriteSession::open_existing(
                &fixture.root.path().join("app.db"),
            )
            .unwrap(),
        );
        let tasks = Arc::new(TaskManager::new());
        let service = StructureRunControlService::new(
            tasks.clone(),
            Arc::new(StructureRunCapabilityPort::ordinary()),
        );
        let planned = service
            .plan(
                &active,
                &PlanRunRequest {
                    submission: StructureSubmission::from_registered(&request).unwrap(),
                    client_request_key: "observed-control".into(),
                },
            )
            .unwrap();
        let observed = Arc::new(Recorded::default());
        let capabilities = Arc::new(
            StructureRunCapabilityPort::ordinary().with_processing_progress(observed.clone()),
        );
        if cancelled {
            let cancel = CancelRunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
                scope: RunScope::Run,
            };
            for _ in 0..2 {
                service
                    .cancel_with_capabilities(&active, &cancel, capabilities.clone())
                    .unwrap();
            }
        } else {
            service
                .start_with_capabilities(
                    &active,
                    &RunRequest {
                        case_id: fixture.case_id.0.clone(),
                        run_id: planned.reference.run_id.clone(),
                    },
                    capabilities,
                )
                .unwrap();
            for (_, result) in tasks.wait_all(Duration::from_secs(10)) {
                result.unwrap();
            }
        }
        let current = StructureRunRepo::new(&fixture.connection)
            .get(&domain::structure::RunKey {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
            })
            .unwrap()
            .unwrap();
        assert_eq!(
            current.state,
            if cancelled {
                RunState::Cancelled
            } else {
                RunState::Succeeded
            }
        );
        let signals = observed.0.lock().unwrap();
        if cancelled {
            // No worker or activity is started; the terminal Run notification
            // must agree with the durable journal and must not repeat.
            let events = read_structure_run_event_page(
                &fixture.connection,
                &fixture.case_id,
                &current.registration.owner,
                planned.event_sequence,
            )
            .unwrap();
            assert_eq!(signals.len(), 1);
            assert_eq!(signals[0].scope, RunSignalScope::Run);
            assert_eq!(Some(&signals[0]), events.signals.last());
            assert!(signals[0].sequence > planned.event_sequence);
        } else {
            assert!(signals.len() > 1);
        }
        assert_eq!(signals.last().unwrap().sequence, current.event_sequence);
        assert!(signals.iter().all(|signal| {
            signal.case_id == fixture.case_id.0
                && signal.run_id == planned.reference.run_id
                && signal.attempt_id == planned.reference.attempt_id
        }));
        assert!(signals
            .windows(2)
            .all(|pair| pair[0].sequence < pair[1].sequence));
    }
}

#[test]
fn a_real_cancelled_run_retry_rejects_old_owner_and_does_not_publish_rollback_events() {
    let mut fixture = fixture::Fixture::new();
    let capture = fixture.source("retry-source", b"actual retry input");
    let request = fixture.request(vec![capture]);
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "run-event-retry",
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
            cancel: &Arc::new(AtomicBool::new(true)),
            capabilities: &app_services::import::StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Cancelled
    );
    let previous =
        structure_run_snapshot_signal(&fixture.connection, &fixture.case_id, owner).unwrap();
    let next = domain::structure::RunOwner {
        key: owner.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    let repository = StructureRunRepo::new(&fixture.connection);
    repository.retry(owner, RunState::Cancelled, &next).unwrap();
    assert!(matches!(
        structure_run_snapshot_signal(&fixture.connection, &fixture.case_id, owner),
        Err(StructureRunEventError::Ownership)
    ));
    let after = previous.sequence;
    let tail =
        read_structure_run_event_page(&fixture.connection, &fixture.case_id, &next, after).unwrap();
    assert_eq!(tail.signals.len(), 1);
    assert_eq!(tail.signals[0].attempt_id, next.attempt_id);
    assert_eq!(tail.signals[0].attempt_number, 2);
    assert!(tail.last_sequence > after);
    let reader =
        persistence_sqlite::CaseReadSession::open(&fixture.root.path().join("app.db")).unwrap();
    let mut writer =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    let rolled_back_transaction =
        writer.with_immediate_tx::<(), persistence_sqlite::DbError>(|transaction| {
            StructureRunRepo::new(&*transaction)
                .transition_in_transaction(&next, RunState::Queued, RunState::Running)
                .unwrap();
            let uncommitted =
                read_structure_run_event_page(&reader, &fixture.case_id, &next, tail.last_sequence)
                    .unwrap();
            assert!(uncommitted.signals.is_empty());
            Err(persistence_sqlite::DbError::System(
                "intentional event visibility rollback".into(),
            ))
        });
    assert!(rolled_back_transaction.is_err());
    let rolled_back =
        read_structure_run_event_page(&reader, &fixture.case_id, &next, tail.last_sequence)
            .unwrap();
    assert!(rolled_back.signals.is_empty());
    assert_eq!(rolled_back.high_water, tail.last_sequence);
    assert!(repository
        .list_events(
            &next.key,
            RunPageRequest::events_after(&next.key, tail.last_sequence + 1, tail.last_sequence),
        )
        .is_err());
}
