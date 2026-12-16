use app_services::tasks as evidence_tasks;
use app_services::tasks::EvidenceTaskError;
use app_services::tasks::EvidenceTaskPlan;
use domain::{
    evidence_task::{
        CalculateEvidenceDigestRequest, DigestAlgorithm, DigestTarget, EvidenceTaskRequest,
        EvidenceTaskResult, EvidenceTaskState,
    },
    DataSourceKind,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use std::sync::atomic::AtomicBool;

use super::fixture::{self, EvidenceCase};

fn plan(
    case: &EvidenceCase,
    connection: &mut persistence_sqlite::CaseWriteSession,
    target: DigestTarget,
) -> EvidenceTaskPlan {
    evidence_tasks::plan(
        connection,
        &case.active.case_root,
        &case.active.meta.id,
        EvidenceTaskRequest::Digest(CalculateEvidenceDigestRequest {
            target,
            algorithm: DigestAlgorithm::Sha256,
            force_recompute: false,
        }),
        None,
    )
    .unwrap()
}

fn execute(
    case: &EvidenceCase,
    connection: &mut persistence_sqlite::CaseWriteSession,
    plan: &EvidenceTaskPlan,
) -> EvidenceTaskResult {
    let EvidenceTaskRequest::Digest(request) = &plan.request else {
        unreachable!()
    };
    evidence_tasks::execute_digest(
        connection,
        &case.active.case_root,
        &case.active.meta.id,
        request,
        &plan.input,
        &AtomicBool::new(false),
        &|_, _| {},
    )
    .map(EvidenceTaskResult::Digest)
    .unwrap()
}

fn require_original_completion(
    case: &EvidenceCase,
    connection: &mut persistence_sqlite::CaseWriteSession,
    first: &EvidenceTaskPlan,
    second: &EvidenceTaskPlan,
) {
    let first_result = execute(case, connection, first);
    let second_result = execute(case, connection, second);
    let (EvidenceTaskResult::Digest(first_digest), EvidenceTaskResult::Digest(second_digest)) =
        (&first_result, &second_result)
    else {
        unreachable!()
    };
    assert_eq!(first_digest.algorithm, second_digest.algorithm);
    assert_eq!(first_digest.scope, second_digest.scope);
    assert_eq!(first_digest.byte_length, second_digest.byte_length);
    assert_ne!(first_digest.value, second_digest.value);
    assert!(matches!(
        evidence_tasks::finish(
            connection,
            &case.active.meta.id,
            &first.task.task_id,
            &first.input,
            &Ok(second_result.clone()),
        ),
        Err(EvidenceTaskError::InvalidState(_))
    ));
    for task in [&first.task, &second.task] {
        let stored = evidence_tasks::get(connection, &case.active.meta.id, &task.task_id).unwrap();
        assert_eq!(stored.state, EvidenceTaskState::Queued);
        assert!(stored.result.is_none());
        let job = JobRepo::new(connection)
            .find_by_id(&domain::JobId(task.task_id.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(job.status, "pending");
        assert!(job.finished_at.is_none());
    }
    for (plan, result) in [(first, first_result), (second, second_result)] {
        evidence_tasks::finish(
            connection,
            &case.active.meta.id,
            &plan.task.task_id,
            &plan.input,
            &Ok(result),
        )
        .unwrap();
        let stored =
            evidence_tasks::get(connection, &case.active.meta.id, &plan.task.task_id).unwrap();
        assert_eq!(stored.state, EvidenceTaskState::Completed);
        assert_eq!(
            JobRepo::new(connection)
                .find_by_id(&domain::JobId(plan.task.task_id.clone()))
                .unwrap()
                .unwrap()
                .status,
            "completed",
        );
    }
}

#[test]
fn same_algorithm_digest_from_another_source_cannot_complete_the_prepared_task() {
    let case = EvidenceCase::new();
    let mut connection = case.active.write_session().unwrap();
    let first_path = case.temp.path().join("first.raw");
    let second_path = case.temp.path().join("second.raw");
    std::fs::write(&first_path, b"first-data").unwrap();
    std::fs::write(&second_path, b"other-data").unwrap();
    case.source(&*connection, "first", &first_path, DataSourceKind::Raw);
    case.source(&*connection, "second", &second_path, DataSourceKind::Raw);
    let first_revision = SourceRevisionRepo::new(&*connection)
        .current(&case.active.meta.id.0, "first")
        .unwrap()
        .0;
    let second_revision = SourceRevisionRepo::new(&*connection)
        .current(&case.active.meta.id.0, "second")
        .unwrap()
        .0;
    let first = plan(
        &case,
        &mut connection,
        DigestTarget::ContainerFile(first_revision),
    );
    let second = plan(
        &case,
        &mut connection,
        DigestTarget::ContainerFile(second_revision),
    );
    require_original_completion(&case, &mut connection, &first, &second);
}

#[test]
fn same_algorithm_digest_from_another_file_cannot_complete_the_prepared_task() {
    let case = EvidenceCase::new();
    let mut connection = case.active.write_session().unwrap();
    let evidence = case.temp.path().join("files");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("first.bin"), b"first-data").unwrap();
    std::fs::write(evidence.join("second.bin"), b"other-data").unwrap();
    let source = case.building_source(
        &*connection,
        "files",
        &evidence,
        DataSourceKind::LogicalDirectory,
    );
    fixture::entry_with_metadata(
        &source,
        "files",
        "first",
        "first.bin",
        10,
        domain::EntryType::File,
        None,
    );
    fixture::entry(&source, "files", "second", "second.bin", 10);
    let first_reference = case.file_reference(&*connection, "ds:files:first");
    let second_reference = case.file_reference(&*connection, "ds:files:second");
    let first = plan(&case, &mut connection, DigestTarget::File(first_reference));
    let second = plan(&case, &mut connection, DigestTarget::File(second_reference));
    require_original_completion(&case, &mut connection, &first, &second);
}
