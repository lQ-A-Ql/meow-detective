use super::*;
use crate::state::require_active_case;
use domain::evidence_task::{DigestAlgorithm, DigestTarget, EvidenceTaskState};
use persistence_sqlite::repositories::JobRepo;

#[test]
fn publication_rejection_commits_the_original_task_and_job_failure() {
    let fixture = crate::evidence_task_jobs::tests::fixture::Fixture::new();
    let mut connection = fixture.connection();
    let active = require_active_case(&fixture.state).unwrap();
    let request =
        EvidenceTaskRequest::Digest(domain::evidence_task::CalculateEvidenceDigestRequest {
            target: DigestTarget::File(fixture.file_ref.clone()),
            algorithm: DigestAlgorithm::Sha256,
            force_recompute: false,
        });
    let plan =
        evidence_tasks::plan(&mut connection, &fixture.root, &fixture.case, request, None).unwrap();
    let EvidenceTaskRequest::Digest(request) = &plan.request else {
        panic!("digest request");
    };
    let output = evidence_tasks::execute_digest(
        &mut connection,
        &fixture.root,
        &fixture.case,
        request,
        &plan.input,
        &AtomicBool::new(false),
        &|_, _| {},
    )
    .unwrap();
    let task_id = plan.task.task_id.clone();
    let context = TaskContext {
        _access: active._access,
        root: fixture.root.clone(),
        db_path: fixture.root.join("app.db"),
        case: fixture.case.clone(),
        app: fixture.app.handle().clone(),
        plan,
        registry: fixture.state.registry_browser().clone(),
        bitlocker: fixture.state.bitlocker_runtime().clone(),
        preview: fixture.state.preview_runtime().clone(),
        capabilities: fixture.state.structure_run_capabilities().clone(),
        projections: crate::case_projection_jobs::runtime(
            fixture.state.task_manager(),
            fixture.state.case_projection_requests(),
            fixture.app.handle(),
        ),
    };
    source_kernel::source_runtime::invalidate_source(
        &fixture.case.0,
        fixture.file_ref.source().unwrap().source_id.as_str(),
    );
    assert!(complete_result(
        &context,
        &mut connection,
        Ok(EvidenceTaskResult::Digest(output)),
    )
    .unwrap()
    .is_err());
    let task = evidence_tasks::get(&connection, &fixture.case, &task_id).unwrap();
    assert_eq!(task.state, EvidenceTaskState::Failed);
    assert!(task.result.is_none());
    assert_eq!(
        JobRepo::new(&connection)
            .find_by_id(&domain::JobId(task_id))
            .unwrap()
            .unwrap()
            .status,
        "failed",
    );
}
