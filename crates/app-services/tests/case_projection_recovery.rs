use app_services::{
    case_projection_service::{
        recover_pending_case_projections, CaseProjectionRuntime, CaseProjectionScheduleError,
    },
    case_service,
    task_runtime::TaskManager,
};
use std::sync::Arc;

#[test]
fn projection_recovery_skips_completed_cases_and_propagates_storage_errors() {
    let directory = tempfile::tempdir().unwrap();
    let case = case_service::create_case(directory.path(), "Projection recovery", None).unwrap();
    let runtime = CaseProjectionRuntime {
        tasks: Arc::new(TaskManager::new()),
        events: None,
    };
    assert!(
        recover_pending_case_projections(&runtime, &case.meta.id.0, &case.case_root)
            .unwrap()
            .is_none()
    );
    case.connection()
        .unwrap()
        .execute("DROP TABLE structure_followup_projections", [])
        .unwrap();
    assert!(matches!(
        recover_pending_case_projections(&runtime, &case.meta.id.0, &case.case_root),
        Err(CaseProjectionScheduleError::Database(_))
    ));
}
