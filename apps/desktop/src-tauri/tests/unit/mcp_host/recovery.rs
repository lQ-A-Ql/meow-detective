use super::*;

#[test]
fn transient_dispatch_retries_and_permanent_failure_only_retries_its_write() {
    let mut recovery = PendingDispatches::default();
    let pending = |id: &str| (id.to_owned(), String::new(), String::new());
    let mut calls = Vec::new();
    let mut attempt = 0;
    for ids in [
        vec![pending("a"), pending("b"), pending("c")],
        vec![pending("a"), pending("c")],
    ] {
        attempt += 1;
        let result = recovery.reconcile(ids, |id, _, _, code| {
            calls.push((id.to_string(), code.map(str::to_owned)));
            match (id, code, attempt) {
                ("a", None, 1) | ("c", Some("INVALID_INPUT"), 1) => {
                    let mut busy = CommandError::io("busy");
                    busy.code = "DB_BUSY".into();
                    Err(busy)
                }
                ("c", None, 1) => Err(CommandError::invalid_input("bad payload")),
                ("b", None, 1) | ("a", None, 2) | ("c", Some("INVALID_INPUT"), 2) => Ok(()),
                _ => panic!("unexpected redispatch"),
            }
        });
        assert_eq!(result.is_ok(), attempt == 2);
    }
    assert_eq!(calls.len(), 6);
    assert!(recovery.settlements.is_empty());
}

#[tokio::test]
async fn busy_report_admission_remains_recoverable_and_publishes_once() {
    use persistence_sqlite::repositories::{JobRepo, McpTaskBindingRepo};
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let state = AppState::new(root.path().to_owned());
    let active = app_services::cases::create_case(root.path(), "Report lock", None).unwrap();
    let mut lock = CaseWriteSession::open_existing(&active.db_path()).unwrap();
    let job = JobRepo::new(&lock)
        .create(&active.meta.id.0, "Report export")
        .unwrap();
    let request = domain::report::ExportReportRequest {
        case_id: active.meta.id.0.clone(),
        format: domain::report::ReportFormat::Json,
        scope: Default::default(),
        data_source_id: None,
        analysis_receipts: Vec::new(),
    };
    McpTaskBindingRepo::new(&lock)
        .prepare_dispatch(&job.0, &serde_json::to_string(&request).unwrap())
        .unwrap();
    state.set_test_case(Some(active));
    let snapshot = crate::state::require_active_case(&state).unwrap();
    let mut recovery = PendingDispatches::default();
    assert_eq!(confirm_dispatch(&lock, &job).unwrap_err().code, "TIMEOUT");
    lock.with_immediate_tx(|tx| -> persistence_sqlite::DbResult<()> {
        assert!(recovery.recover(&state, &snapshot).is_err());
        assert!(recovery.settlements.is_empty());
        assert!(McpTaskBindingRepo::new(tx).awaiting_dispatch(&job.0)?);
        Ok(())
    })
    .unwrap();
    let failed = state
        .task_manager()
        .wait_task(&job.0, Duration::from_secs(5));
    assert_eq!(failed, Some(Err("DB_BUSY".to_owned())));
    recovery.recover(&state, &snapshot).unwrap();
    confirm_dispatch(&lock, &job).unwrap();
    assert_eq!(
        state
            .task_manager()
            .wait_task(&job.0, Duration::from_secs(10)),
        Some(Ok(()))
    );
    recovery.recover(&state, &snapshot).unwrap();
    assert_eq!(
        JobRepo::new(&lock)
            .find_by_id(&job)
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    assert_eq!(
        app_services::investigation::get_report_history(&lock, &snapshot.case_id)
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn deferred_failure_is_scoped_to_the_original_session() {
    use persistence_sqlite::repositories::JobRepo;
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let active =
        app_services::cases::create_case(temporary.path(), "Session handoff", None).unwrap();
    let db = CaseWriteSession::open_existing(&active.db_path()).unwrap();
    let case = active.meta.id.clone();
    let root = active.case_root.clone();
    let session = active.session_id.clone();
    let job = JobRepo::new(&db).create(&case.0, "Report export").unwrap();
    state.set_test_case(Some(active));
    retry_write(
        state.case_session_reader(),
        "retired".into(),
        case.clone(),
        root.clone(),
        job.clone(),
    )
    .await;
    assert_eq!(
        JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
        "pending"
    );
    retry_write(
        state.case_session_reader(),
        session,
        case,
        root,
        job.clone(),
    )
    .await;
    assert_eq!(
        JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
        "failed"
    );
}
