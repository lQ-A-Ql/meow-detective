#[path = "evidence_task_protocol/cancellation.rs"]
mod cancellation;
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
        .with_conn(|connection| {
            let _source = case.source(connection, "source", &path, domain::DataSourceKind::Raw);
            Ok(())
        })
        .unwrap();
    case
}

fn reference(connection: &rusqlite::Connection, case: &fixture::EvidenceCase) -> SourceRevisionRef {
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
        .current(&case.active.meta.id.0, "source")
        .unwrap()
        .0
}

#[test]
fn queued_tasks_reuse_exact_inputs_and_reject_foreign_case_queries() {
    let case = case();
    case.active
        .with_conn(|connection| {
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
        .with_conn(|connection| {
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
                Ok(model::EvidenceTaskResult::Digest(result)),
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
        .with_conn(|connection| {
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
                connection
                    .query_row("SELECT COUNT(*) FROM evidence_tasks", [], |row| row.get(0))?;
            assert_eq!(count, 0);
            Ok(())
        })
        .unwrap();
}

#[test]
fn interrupted_task_records_are_typed_and_retryable() {
    let case = case();
    case.active
        .with_conn(|connection| {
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
