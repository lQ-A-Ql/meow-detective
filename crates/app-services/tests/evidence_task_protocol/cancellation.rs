use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
        Arc, Barrier,
    },
    thread,
    time::Duration,
};

use app_services::tasks as evidence_tasks;
use app_services::tasks::EvidenceTaskError;
use app_services::tasks::EvidenceTaskPlan;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{
    evidence_task::{EvidenceTaskRequest, EvidenceTaskResult, EvidenceTaskState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::EvidenceTaskRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use super::{case, fixture, reference, request};

const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WRITE_CONTENTION_WINDOW: Duration = Duration::from_millis(50);

fn open_connection(case: &fixture::EvidenceCase) -> CaseWriteSession {
    persistence_sqlite::CaseWriteSession::open_existing(&case.active.db_path()).unwrap()
}

fn running_task(case: &fixture::EvidenceCase) -> EvidenceTaskPlan {
    let mut connection = open_connection(case);
    let request = request(&reference(&connection, case), false);
    let plan = evidence_tasks::plan(
        &mut connection,
        &case.active.case_root,
        &case.active.meta.id,
        request,
        None,
    )
    .unwrap();
    let job = JobId(plan.task.task_id.clone());
    assert_eq!(
        evidence_tasks::start_evidence_job(&mut connection, &case.active.meta.id, &job).unwrap(),
        evidence_tasks::JobAdmission::Started
    );
    evidence_tasks::progress(&mut connection, &case.active.meta.id, &job.0, 0, 14).unwrap();
    plan
}

fn digest(
    case: &fixture::EvidenceCase,
    plan: &EvidenceTaskPlan,
    cancel: &AtomicBool,
) -> Result<EvidenceTaskResult, EvidenceTaskError> {
    let EvidenceTaskRequest::Digest(request) = &plan.request else {
        unreachable!()
    };
    let mut connection = open_connection(case);
    evidence_tasks::execute_digest(
        &mut connection,
        &case.active.case_root,
        &case.active.meta.id,
        request,
        &plan.input,
        cancel,
        &|_, _| {},
    )
    .map(EvidenceTaskResult::Digest)
}

fn cancel_in_transaction(transaction: &CaseWriteTx<'_>, case_id: &CaseId, task_id: &str) -> bool {
    EvidenceTaskRepo::new(transaction)
        .request_cancel(&case_id.0, task_id)
        .unwrap();
    JobRepo::new(transaction)
        .mark_cancelling(&JobId(task_id.into()), "Cancellation requested")
        .unwrap()
}

fn cancel_and_commit(connection: &mut CaseWriteSession, case_id: &CaseId, task_id: &str) -> bool {
    connection
        .with_deferred_tx(|transaction| {
            Ok::<_, persistence_sqlite::DbError>(cancel_in_transaction(
                transaction,
                case_id,
                task_id,
            ))
        })
        .unwrap()
}

fn finish_behind_cancellation_writer(
    case: &fixture::EvidenceCase,
    task_id: &str,
    input: &evidence_tasks::PreparedTaskInput,
    result: Result<EvidenceTaskResult, EvidenceTaskError>,
) {
    let mut cancelling = open_connection(case);
    let mut finishing = open_connection(case);
    let (entered, waiting) = mpsc::sync_channel(1);
    let (completed, finished) = mpsc::sync_channel(1);
    persistence_sqlite::test_fixtures::on_next_transaction_start(&mut finishing, move || {
        entered.send(()).unwrap();
    })
    .unwrap();
    let case_id = case.active.meta.id.clone();
    thread::scope(|scope| {
        let premature = cancelling
            .with_immediate_tx(|transaction| {
                assert!(cancel_in_transaction(
                    transaction,
                    &case.active.meta.id,
                    task_id
                ));
                scope.spawn(move || {
                    completed
                        .send(evidence_tasks::finish(
                            &mut finishing,
                            &case_id,
                            task_id,
                            input,
                            &result,
                        ))
                        .unwrap();
                });
                waiting.recv_timeout(WAIT_LIMIT).unwrap();
                Ok::<_, persistence_sqlite::DbError>(finished.recv_timeout(WRITE_CONTENTION_WINDOW))
            })
            .unwrap();
        assert!(
            matches!(premature, Err(RecvTimeoutError::Timeout)),
            "task completion returned while another transaction owned the writer: {premature:?}"
        );
        finished.recv_timeout(WAIT_LIMIT).unwrap().unwrap();
    });
}

fn assert_terminal_and_late_cancellation(
    case: &fixture::EvidenceCase,
    task_id: &str,
    expected: EvidenceTaskState,
) {
    let connection = open_connection(case);
    let task = evidence_tasks::get(&connection, &case.active.meta.id, task_id).unwrap();
    let job = JobRepo::new(&connection)
        .find_by_id(&JobId(task_id.into()))
        .unwrap()
        .unwrap();
    assert_eq!(task.state, expected);
    assert_eq!(job.status, expected.as_str());
    assert!(job.finished_at.is_some());
    assert_eq!(
        EvidenceTaskRepo::new(&connection)
            .active_count(&case.active.meta.id.0)
            .unwrap(),
        0
    );
    let mut late = open_connection(case);
    assert!(!cancel_and_commit(&mut late, &case.active.meta.id, task_id));
    assert!(!cancel_and_commit(&mut late, &case.active.meta.id, task_id));
    assert_eq!(
        evidence_tasks::get(&connection, &case.active.meta.id, task_id).unwrap(),
        task
    );
    let unchanged = JobRepo::new(&connection)
        .find_by_id(&JobId(task_id.into()))
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            unchanged.status,
            unchanged.progress,
            unchanged.detail,
            unchanged.finished_at
        ),
        (job.status, job.progress, job.detail, job.finished_at)
    );
}

#[test]
fn repeated_concurrent_cancellation_keeps_one_cancelled_task_and_job() {
    let case = case();
    let plan = running_task(&case);
    let task_id = &plan.task.task_id;
    let cancellation = AtomicBool::new(false);
    let barrier = Arc::new(Barrier::new(3));
    let writers = [open_connection(&case), open_connection(&case)];
    let changes = thread::scope(|scope| {
        let workers = writers.map(|mut connection| {
            let barrier = Arc::clone(&barrier);
            let case_id = &case.active.meta.id;
            let cancellation = &cancellation;
            scope.spawn(move || {
                barrier.wait();
                cancellation.store(true, Ordering::Release);
                cancel_and_commit(&mut connection, case_id, task_id)
            })
        });
        barrier.wait();
        workers.map(|worker| worker.join().unwrap())
    });
    assert_eq!(changes.into_iter().filter(|changed| *changed).count(), 1);
    let mut connection = open_connection(&case);
    assert_eq!(
        evidence_tasks::get(&connection, &case.active.meta.id, task_id)
            .unwrap()
            .state,
        EvidenceTaskState::Cancelling
    );
    let result = digest(&case, &plan, &cancellation);
    assert_eq!(
        result.as_ref().unwrap_err().category(),
        ErrorCategory::Cancelled
    );
    evidence_tasks::finish(
        &mut connection,
        &case.active.meta.id,
        task_id,
        &plan.input,
        &result,
    )
    .unwrap();
    assert_terminal_and_late_cancellation(&case, task_id, EvidenceTaskState::Cancelled);
}

#[test]
fn committed_digest_finish_waits_for_cancellation_and_preserves_the_actual_result() {
    let case = case();
    let plan = running_task(&case);
    let result = digest(&case, &plan, &AtomicBool::new(false)).unwrap();
    let EvidenceTaskResult::Digest(actual) = &result else {
        unreachable!()
    };
    assert_eq!(
        actual.value,
        infrastructure::hashing::sha256_bytes(b"evidence bytes")
    );
    finish_behind_cancellation_writer(&case, &plan.task.task_id, &plan.input, Ok(result.clone()));
    assert_terminal_and_late_cancellation(&case, &plan.task.task_id, EvidenceTaskState::Completed);
    let stored = evidence_tasks::get(
        &open_connection(&case),
        &case.active.meta.id,
        &plan.task.task_id,
    )
    .unwrap();
    assert_eq!(stored.result, Some(result));
    assert_eq!((stored.bytes_processed, stored.total_bytes), (14, 14));
}

#[test]
fn failed_digest_during_cancellation_finishes_both_records_and_rejects_late_cancel() {
    let case = case();
    let plan = running_task(&case);
    persistence_sqlite::repositories::SourceRevisionRepo::new(&open_connection(&case))
        .bind(
            &case.active.meta.id.0,
            "source",
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId::new("replaced-during-task").unwrap(),
                14,
                None,
            ),
            true,
        )
        .unwrap();
    let result = digest(&case, &plan, &AtomicBool::new(false));
    let error = result.as_ref().unwrap_err();
    assert_ne!(error.category(), ErrorCategory::Cancelled);
    let code = error.code().unwrap_or("EVIDENCE_TASK_FAILED");
    finish_behind_cancellation_writer(&case, &plan.task.task_id, &plan.input, result);
    assert_terminal_and_late_cancellation(&case, &plan.task.task_id, EvidenceTaskState::Failed);
    let stored = evidence_tasks::get(
        &open_connection(&case),
        &case.active.meta.id,
        &plan.task.task_id,
    )
    .unwrap();
    assert_eq!(stored.error_code.as_deref(), Some(code));
    assert!(stored.result.is_none());
}
