#[path = "evidence_task_protocol/cancellation.rs"]
mod cancellation;
#[path = "evidence_task_protocol/digest_identity.rs"]
mod digest_identity;
#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence_tasks;
use domain::{
    evidence_task::{self as model, EvidenceTaskState},
    structure::SourceRevisionRef,
};
use std::sync::atomic::AtomicBool;

fn request(reference: &SourceRevisionRef, force_recompute: bool) -> model::EvidenceTaskRequest {
    model::EvidenceTaskRequest::Digest(model::CalculateEvidenceDigestRequest {
        target: model::DigestTarget::ContainerFile(reference.clone()),
        algorithm: model::DigestAlgorithm::Sha256,
        force_recompute,
    })
}

fn case() -> fixture::EvidenceCase {
    let case = fixture::EvidenceCase::new();
    let path = case.temp.path().join("source.raw");
    std::fs::write(&path, b"evidence bytes").unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let _source = case.source(connection, "source", &path, domain::DataSourceKind::Raw);
            Ok(())
        })
        .unwrap();
    case
}

fn reference(
    connection: &impl persistence_sqlite::CaseWriteAccess,
    case: &fixture::EvidenceCase,
) -> SourceRevisionRef {
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
        .current(&case.active.meta.id.0, "source")
        .unwrap()
        .0
}

#[test]
fn queued_tasks_reuse_exact_inputs_and_reject_foreign_case_queries() {
    let case = case();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = reference(connection, &case);
            let first = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, false),
                None,
            )
            .unwrap();
            let second = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, false),
                None,
            )
            .unwrap();
            assert!(first.launch);
            assert!(!second.launch);
            assert_eq!(first.task.task_id, second.task.task_id);
            assert_eq!(first.task.input, second.task.input);
            assert!(evidence_tasks::get(
                connection,
                &domain::CaseId("other".into()),
                &first.task.task_id
            )
            .is_err());
            let foreign = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &domain::CaseId("other".into()),
                request(&source, false),
                None,
            );
            assert!(foreign.is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn real_digest_completion_is_reused_and_forced_calculation_has_an_independent_attempt() {
    let case = case();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = reference(connection, &case);
            let first = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, false),
                None,
            )
            .unwrap();
            let model::EvidenceTaskRequest::Digest(digest) = &first.request else {
                unreachable!()
            };
            let result = evidence_tasks::execute_digest(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                digest,
                &first.input,
                &AtomicBool::new(false),
                &|_, _| {},
            )
            .unwrap();
            assert_eq!(
                result.value,
                infrastructure::hashing::sha256_bytes(b"evidence bytes")
            );
            evidence_tasks::finish(
                connection,
                &case.active.meta.id,
                &first.task.task_id,
                &first.input,
                &Ok(model::EvidenceTaskResult::Digest(result)),
            )
            .unwrap();
            let stored =
                evidence_tasks::get(connection, &case.active.meta.id, &first.task.task_id).unwrap();
            assert_eq!(stored.state, EvidenceTaskState::Completed);
            let repeated = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, false),
                None,
            )
            .unwrap();
            assert!(!repeated.launch);
            assert_eq!(repeated.task.task_id, first.task.task_id);
            let forced = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, true),
                None,
            )
            .unwrap();
            assert!(forced.launch);
            assert_ne!(forced.task.task_id, first.task.task_id);
            Ok(())
        })
        .unwrap();
}

#[test]
fn replaced_source_revision_is_rejected_before_task_registration() {
    let case = case();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = reference(connection, &case);
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                connection,
            )
            .bind(
                &case.active.meta.id.0,
                "source",
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId("replacement".into()),
                    14,
                    None,
                ),
                true,
            )
            .unwrap();
            assert!(evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, false),
                None
            )
            .is_err());
            let count: u64 =
                persistence_sqlite::test_fixtures::app_services::integration::evidence::evidence_task_count(&*connection)?;
            assert_eq!(count, 0);
            Ok(())
        })
        .unwrap();
}

#[test]
fn interrupted_task_records_are_typed_and_retryable() {
    let case = case();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = reference(connection, &case);
            let first = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, false),
                None,
            )
            .unwrap();
            app_services::job_service::recover_interrupted_jobs(connection).unwrap();
            let recovered =
                evidence_tasks::get(connection, &case.active.meta.id, &first.task.task_id).unwrap();
            assert_eq!(recovered.state, EvidenceTaskState::Failed);
            assert_eq!(recovered.error_code.as_deref(), Some("interrupted"));
            let retry = evidence_tasks::plan(
                connection,
                &case.active.case_root,
                &case.active.meta.id,
                request(&source, false),
                None,
            )
            .unwrap();
            assert!(retry.launch);
            assert_ne!(first.task.task_id, retry.task.task_id);
            Ok(())
        })
        .unwrap();
}

#[test]
fn prepared_task_rejects_a_changed_digest_algorithm_before_execution() {
    let case = case();
    let mut connection = case.active.write_session().unwrap();
    let source = reference(&*connection, &case);
    let plan = evidence_tasks::plan(
        &mut connection,
        &case.active.case_root,
        &case.active.meta.id,
        request(&source, false),
        None,
    )
    .unwrap();
    let model::EvidenceTaskRequest::Digest(mut changed) = plan.request.clone() else {
        unreachable!()
    };
    changed.algorithm = model::DigestAlgorithm::Sha1;
    let before: u64 = persistence_sqlite::test_fixtures::app_services::integration::evidence::evidence_digest_count(&*connection)
        .unwrap();
    assert!(matches!(
        evidence_tasks::execute_digest(
            &mut connection,
            &case.active.case_root,
            &case.active.meta.id,
            &changed,
            &plan.input,
            &AtomicBool::new(false),
            &|_, _| {},
        ),
        Err(evidence_tasks::EvidenceTaskError::InputChanged)
    ));
    let after: u64 = persistence_sqlite::test_fixtures::app_services::integration::evidence::evidence_digest_count(&*connection)
        .unwrap();
    assert_eq!(before, after);
}

#[test]
fn task_completion_requires_the_same_prepared_request_and_preserves_both_jobs() {
    let case = case();
    let mut connection = case.active.write_session().unwrap();
    let source = reference(&*connection, &case);
    let first = evidence_tasks::plan(
        &mut connection,
        &case.active.case_root,
        &case.active.meta.id,
        request(&source, false),
        None,
    )
    .unwrap();
    let model::EvidenceTaskRequest::Digest(mut changed) = first.request.clone() else {
        unreachable!()
    };
    changed.algorithm = model::DigestAlgorithm::Sha1;
    let second = evidence_tasks::plan(
        &mut connection,
        &case.active.case_root,
        &case.active.meta.id,
        model::EvidenceTaskRequest::Digest(changed.clone()),
        None,
    )
    .unwrap();
    let result = evidence_tasks::execute_digest(
        &mut connection,
        &case.active.case_root,
        &case.active.meta.id,
        &changed,
        &second.input,
        &AtomicBool::new(false),
        &|_, _| {},
    )
    .map(model::EvidenceTaskResult::Digest);
    assert!(result.is_ok());
    assert!(matches!(
        evidence_tasks::finish(
            &mut connection,
            &case.active.meta.id,
            &first.task.task_id,
            &second.input,
            &result,
        ),
        Err(evidence_tasks::EvidenceTaskError::InputChanged)
    ));
    assert!(matches!(
        evidence_tasks::finish(
            &mut connection,
            &case.active.meta.id,
            &first.task.task_id,
            &first.input,
            &result,
        ),
        Err(evidence_tasks::EvidenceTaskError::InvalidState(_))
    ));
    for id in [&first.task.task_id, &second.task.task_id] {
        let task = evidence_tasks::get(&*connection, &case.active.meta.id, id).unwrap();
        assert_eq!(task.state, EvidenceTaskState::Queued);
        assert!(task.result.is_none());
        let job = persistence_sqlite::repositories::job_repo::JobRepo::new(&*connection)
            .find_by_id(&domain::JobId(id.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(job.status, "pending");
        assert!(job.finished_at.is_none());
    }
}
