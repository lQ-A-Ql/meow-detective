use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::analysis_query::AnalysisExtractionProgressDto;
use domain::import::TimelineWork;
use domain::structure::{
    canonical_identity, RunOwner, RunState, StructureBootstrapResult, StructureInputRef,
    TargetFailure,
};
use domain::structure_query::RunSignal;
use import_core::native_processing_service::NativeProcessingProgress;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::{
    structure_import_service::publish_import_outcome,
    structure_run_service::{execute_structure_run, StructureRunExecution},
};

use super::fixture::Fixture;

struct CancelMemberTimeline {
    database: PathBuf,
    owner: RunOwner,
    source_id: String,
    target_id: String,
    requested: AtomicBool,
}

impl NativeProcessingProgress for CancelMemberTimeline {
    fn run_changed(&self, _signal: &RunSignal) {}

    fn analysis(&self, _progress: AnalysisExtractionProgressDto) {}

    fn timeline(
        &self,
        _case_id: &str,
        source_id: &str,
        _work: TimelineWork,
        _done: u64,
        _total: Option<u64>,
    ) {
        if source_id != self.source_id || self.requested.swap(true, Ordering::AcqRel) {
            return;
        }
        let connection =
            persistence_sqlite::CaseWriteSession::open_existing(&self.database).unwrap();
        StructureRunControlRepo::new(&connection)
            .cancel(
                &self.owner,
                &RunControlScope::Targets {
                    target_ids: BTreeSet::from([self.target_id.clone()]),
                },
            )
            .unwrap();
    }
}

#[test]
fn cancelled_retry_before_bootstrap_preserves_selection_and_publishes_cancellation() {
    let mut fixture = Fixture::evidence_set(false);
    let expected_inputs = fixture
        .submission
        .inputs
        .iter()
        .map(|input| input.source_id().to_owned())
        .collect::<BTreeSet<_>>();
    for attempt in 0..2 {
        if attempt == 1 {
            retry_attempt(&mut fixture, RunState::Cancelled, &RunControlScope::Run);
        }
        let state = fixture.execute(true).unwrap();
        assert_eq!(state, RunState::Cancelled);
        let selection = StructureRunControlRepo::new(&fixture.runtime.connection)
            .attempt_selection(&fixture.owner)
            .unwrap()
            .unwrap();
        assert_eq!(selection.input_source_ids, expected_inputs);
        assert_eq!(selection.target_ids.len(), expected_inputs.len());
        assert!(selection.work_keys.is_empty());
        for input in &fixture.submission.inputs {
            let StructureInputRef::Intake { intake } = input else {
                panic!("evidence-set import must retain its actual input ticket");
            };
            assert!(StructureRunInputRepo::new(&fixture.runtime.connection)
                .find(&fixture.owner, &intake.ticket_id)
                .unwrap()
                .is_none());
        }
        let activities = StructureRunRepo::new(&fixture.runtime.connection)
            .list_activities(
                &fixture.owner.key,
                &fixture.owner.attempt_id,
                RunPageRequest::default(),
            )
            .unwrap();
        assert!(activities.entries.is_empty());
        assert!(activities.next_cursor.is_none());
        publish_import_outcome(
            &mut fixture.runtime.connection,
            fixture.runtime.root.path(),
            &fixture.owner,
            state,
        )
        .unwrap();
        assert_eq!(
            StructureRunRepo::new(&fixture.runtime.connection)
                .get(&fixture.owner.key)
                .unwrap()
                .unwrap()
                .state,
            RunState::Cancelled
        );
        let job = fixture.job();
        assert_eq!(job.status, "cancelled");
        assert_eq!(
            (job.warning_count, job.skipped_count, job.failed_count),
            (0, 0, 0)
        );
        assert!(!job.partial);
    }
}

#[test]
fn selective_member_retry_preserves_the_successful_member_and_counts_the_entire_set() {
    assert_selective_member_retry(false);
}

#[test]
fn selective_member_retry_preserves_the_failed_member_and_keeps_the_set_partial() {
    assert_selective_member_retry(true);
}

fn assert_selective_member_retry(missing_unselected_input: bool) {
    let mut fixture = Fixture::evidence_set(false);
    if missing_unselected_input {
        std::fs::remove_file(fixture.input_root.join("a-readable.raw")).unwrap();
    }
    let selected_source = fixture
        .submission
        .import_options
        .as_ref()
        .unwrap()
        .sources
        .iter()
        .find(|source| source.import_set.as_ref().unwrap().index == 1)
        .unwrap()
        .source_id
        .clone();
    let selected_input = fixture
        .submission
        .inputs
        .iter()
        .find(|input| input.source_id() == selected_source)
        .unwrap();
    let StructureInputRef::Intake { intake } = selected_input else {
        panic!("evidence-set import must retain its actual input ticket");
    };
    let ticket = intake.ticket_id.clone();
    let unselected_input = fixture
        .submission
        .inputs
        .iter()
        .find(|input| input.source_id() != selected_source)
        .unwrap();
    let StructureInputRef::Intake { intake } = unselected_input else {
        panic!("evidence-set import must retain its actual input ticket");
    };
    let unselected_ticket = intake.ticket_id.clone();
    let cancellation = Arc::new(CancelMemberTimeline {
        database: fixture.runtime.root.path().join("app.db"),
        owner: fixture.owner.clone(),
        source_id: selected_source.clone(),
        target_id: selected_input.identity().unwrap(),
        requested: AtomicBool::new(false),
    });
    let capabilities =
        StructureRunCapabilityPort::ordinary().with_processing_progress(cancellation.clone());
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut fixture.runtime.connection,
        case_root: fixture.runtime.root.path(),
        active_case_id: &fixture.runtime.case_id,
        owner: &fixture.owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &capabilities,
    })
    .unwrap();
    assert!(cancellation.requested.load(Ordering::Acquire));
    assert_eq!(state, RunState::Partial);
    publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();
    let set_id = fixture.plan.as_ref().unwrap().import_set_id.clone();
    let before = LinuxImportSetRepo::new(&fixture.runtime.connection)
        .find_members(&set_id)
        .unwrap();
    assert_eq!(before.len(), 2);
    assert_eq!(
        before[0].import_state,
        if missing_unselected_input {
            "failed"
        } else {
            "ready"
        }
    );
    assert_eq!(before[1].import_state, "ready");
    let previous_owner = fixture.owner.clone();
    let unselected_record = StructureRunInputRepo::new(&fixture.runtime.connection)
        .find(&previous_owner, &unselected_ticket)
        .unwrap()
        .unwrap();
    if missing_unselected_input {
        assert!(matches!(
            &unselected_record.result,
            StructureBootstrapResult::Failed {
                failure: TargetFailure::IoUnavailable,
                ..
            }
        ));
    }
    let input = StructureRunInputRepo::new(&fixture.runtime.connection)
        .find(&fixture.owner, &ticket)
        .unwrap()
        .unwrap();
    let target_id =
        canonical_identity("source-capture-v1", input.result.capture().unwrap()).unwrap();
    retry_attempt(
        &mut fixture,
        state,
        &RunControlScope::Targets {
            target_ids: BTreeSet::from([target_id]),
        },
    );
    let state = fixture.execute(false).unwrap();
    assert_eq!(state, RunState::Succeeded);
    let selection = StructureRunControlRepo::new(&fixture.runtime.connection)
        .attempt_selection(&fixture.owner)
        .unwrap()
        .unwrap();
    assert_eq!(
        selection.input_source_ids,
        BTreeSet::from([selected_source])
    );
    assert!(StructureRunInputRepo::new(&fixture.runtime.connection)
        .find(&fixture.owner, &unselected_ticket)
        .unwrap()
        .is_none());
    publish_import_outcome(
        &mut fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();
    let after = LinuxImportSetRepo::new(&fixture.runtime.connection)
        .find_members(&set_id)
        .unwrap();
    assert_eq!(after[0], before[0]);
    assert_eq!(after[1].import_state, "ready");
    assert_eq!(
        StructureRunInputRepo::new(&fixture.runtime.connection)
            .find(&previous_owner, &unselected_ticket)
            .unwrap(),
        Some(unselected_record)
    );
    let totals = persistence_sqlite::test_fixtures::import_set_outcome(
        &fixture.runtime.connection,
        &fixture.runtime.case_id.0,
        &set_id,
    )
    .unwrap();
    let expected = if missing_unselected_input {
        ("partial".into(), 1, 1, before[0].last_error.clone())
    } else {
        ("ready".into(), 2, 0, None)
    };
    assert_eq!(totals, expected);
    assert_eq!(
        StructureRunRepo::new(&fixture.runtime.connection)
            .get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Succeeded
    );
    let job = fixture.job();
    assert_eq!(job.status, "completed");
    assert!(!job.partial);
}

fn retry_attempt(fixture: &mut Fixture, state: RunState, scope: &RunControlScope) {
    let next = RunOwner {
        key: fixture.owner.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    StructureRunControlRepo::new(&fixture.runtime.connection)
        .retry(&fixture.owner, state, &next, scope, "retry-import-outcome")
        .unwrap();
    assert!(JobRepo::new(&fixture.runtime.connection)
        .start(&fixture.job)
        .unwrap());
    fixture.owner = next;
}
