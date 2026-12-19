use super::*;
use transport::CommandError;

#[tokio::test]
async fn cancellation_after_admission_uses_the_bound_job_even_when_submission_returns_an_error() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let active = app_services::cases::create_case(temporary.path(), "Bound report", None).unwrap();
    let case = CaseContext {
        case_id: active.meta.id.0.clone(),
        session_id: active.session_id.clone(),
    };
    let admitted = {
        let mut connection = active.write_session().unwrap();
        mcp_adapter::task_submission::report(
            &app_services::cases::CaseOperations,
            mcp_adapter::task_submission::TaskSubmission {
                connection: &mut connection,
                root: &active.case_root,
                case_id: &active.meta.id,
                session_id: &active.session_id,
                principal_id: "http",
                idempotency_key: None,
            },
            domain::report::ReportFormat::Json,
        )
        .unwrap()
    };
    state.set_test_case(Some(active));
    let task = BackgroundTask::Report(admitted.job_id);
    let stale = CaseContext {
        session_id: "previous".into(),
        ..case.clone()
    };
    let cancel = |context: &CaseContext| {
        cancel_during_submission(
            &state,
            context,
            Some(&task),
            CommandError::cancelled("cancelled"),
        )
    };
    assert!(matches!(cancel(&stale), TaskExit::Error(_)));
    assert!(
        matches!(read_background_task(&state, &case, &task), Ok((status, _)) if status == "pending")
    );
    assert!(matches!(cancel(&case), TaskExit::Cancelled));
    assert!(
        matches!(read_background_task(&state, &case, &task), Ok((status, _)) if status == "cancelled")
    );
    let missing = BackgroundTask::Report(domain::JobId("missing".into()));
    assert!(matches!(
        cancel_background_task(&state, &case, &missing),
        Err(TaskExit::Error(_))
    ));
    assert!(matches!(
        cancel_during_submission(&state, &case, None, CommandError::internal("failed")),
        TaskExit::Error(_)
    ));
}
