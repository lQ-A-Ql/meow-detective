#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

use domain::structure::{ByteRange, RunState, StructureGoal, StructureSubmission, TargetSelector};
use import_core::native_processing_service::NativeProcessingProgress;
use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
use structure_runtime::{
    structure_run_event_service::{
        observe_structure_run, read_structure_run_event_page, structure_run_snapshot_signal,
        StructureRunEventError,
    },
    structure_run_service::{execute_structure_run, submit_structure_run, StructureRunExecution},
};
use transport::dto::{StructureRunSignalDto, StructureRunSignalScopeDto};

#[derive(Default)]
struct Recorded(Mutex<Vec<StructureRunSignalDto>>);

impl NativeProcessingProgress for Recorded {
    fn run_changed(&self, signal: &StructureRunSignalDto) {
        self.0.lock().unwrap().push(signal.clone());
    }
    fn analysis(&self, _: transport::dto::AnalysisExtractionProgressDto) {}
    fn timeline(
        &self,
        _: &str,
        _: &str,
        _: transport::dto::TaskProgressWorkDto,
        _: u64,
        _: Option<u64>,
    ) {
    }
}

#[test]
fn actual_raw_run_emits_committed_activity_and_target_sequences_and_reconnects() {
    let fixture = fixture::Fixture::new();
    let capture = fixture.source("event-source", &b"actual RAW event proof".repeat(16));
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    let view = evidence_access::structure_access::registered_block_view_id(
        &fixture.connection,
        &capture.source,
    )
    .unwrap();
    request.targets = (0..17)
        .map(|index| TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(index * 8, 8).unwrap(),
        })
        .collect();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "run-event-read",
        None,
    )
    .unwrap();
    let owner = &creation.run.registration.owner;
    let observed = Arc::new(Recorded::default());
    let capabilities =
        app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary();
    let state = observe_structure_run(
        fixture.root.path(),
        &fixture.case_id,
        owner,
        Some(observed.clone()),
        || {
            execute_structure_run(StructureRunExecution {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                active_case_id: &fixture.case_id,
                owner,
                cancel: &Arc::new(AtomicBool::new(false)),
                capabilities: &capabilities,
            })
        },
    )
    .unwrap();
    assert_eq!(state, RunState::Succeeded);
    let repository = StructureRunRepo::new(&fixture.connection);
    let current = repository.get(&owner.key).unwrap().unwrap();
    let recorded = observed.0.lock().unwrap();
    assert!(recorded.windows(2).all(|pair| {
        pair[0].sequence.parse::<u64>().unwrap() < pair[1].sequence.parse::<u64>().unwrap()
    }));
    assert_eq!(
        recorded.last().unwrap().sequence,
        current.event_sequence.to_string()
    );
    assert!(recorded
        .iter()
        .any(|signal| matches!(signal.scope, StructureRunSignalScopeDto::Target { .. })));
    let activities = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    for signal in recorded.iter() {
        signal.validate().unwrap();
        assert_eq!(signal.case_id, fixture.case_id.0);
        assert_eq!(signal.run_id, owner.key.run_id);
        assert_eq!(signal.attempt_id, owner.attempt_id);
        if let StructureRunSignalScopeDto::Activity {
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
    assert_eq!(restored.sequence, current.event_sequence.to_string());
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
fn a_real_cancelled_run_retry_rejects_old_owner_and_does_not_publish_rollback_events() {
    let fixture = fixture::Fixture::new();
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
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(true)),
            capabilities:
                &app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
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
    let after = previous.sequence.parse::<u64>().unwrap();
    let tail =
        read_structure_run_event_page(&fixture.connection, &fixture.case_id, &next, after).unwrap();
    assert_eq!(tail.signals.len(), 1);
    assert_eq!(tail.signals[0].attempt_id, next.attempt_id);
    assert_eq!(tail.signals[0].attempt_number, 2);
    assert!(tail.last_sequence > after);
    let reader = persistence_sqlite::connection::open_existing_case_read_only(
        &fixture.root.path().join("app.db"),
    )
    .unwrap();
    let transaction = fixture.connection.unchecked_transaction().unwrap();
    StructureRunRepo::new(&transaction)
        .transition_in_transaction(&next, RunState::Queued, RunState::Running)
        .unwrap();
    let uncommitted =
        read_structure_run_event_page(&reader, &fixture.case_id, &next, tail.last_sequence)
            .unwrap();
    assert!(uncommitted.signals.is_empty());
    transaction.rollback().unwrap();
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
