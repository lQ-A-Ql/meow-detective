use app_services::cases as case_service;
use app_services::cases::recover_pending_case_projections;
use app_services::cases::CaseProjectionRuntime;
use app_services::cases::CaseProjectionScheduleError;
use source_kernel::task_runtime::TaskManager;
use std::sync::Arc;

#[path = "support/evidence_case.rs"]
mod fixture;

#[test]
fn projection_recovery_skips_completed_cases_and_propagates_storage_errors() {
    let directory = tempfile::tempdir().unwrap();
    let case = case_service::create_case(directory.path(), "Projection recovery", None).unwrap();
    let runtime = CaseProjectionRuntime {
        tasks: Arc::new(TaskManager::new()),
        events: None,
    };
    assert!(recover_pending_case_projections(
        &runtime,
        &app_services::cases::CaseWriteSession::open_existing(&(&case.case_root).join("app.db"))
            .unwrap(),
        &case.meta.id.0,
        &case.case_root
    )
    .unwrap()
    .is_none());
    persistence_sqlite::test_fixtures::drop_followup_projections(&*case.write_session().unwrap())
        .unwrap();
    assert!(matches!(
        recover_pending_case_projections(
            &runtime,
            &app_services::cases::CaseWriteSession::open_existing(
                &(&case.case_root).join("app.db")
            )
            .unwrap(),
            &case.meta.id.0,
            &case.case_root
        ),
        Err(CaseProjectionScheduleError::Database(_))
    ));
}

#[test]
fn source_publication_requests_survive_reopen_and_preserve_newer_generations() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let connection = case.active.write_session().unwrap();
    let mut source = case.source(
        &*connection,
        "source",
        &evidence,
        domain::DataSourceKind::LogicalDirectory,
    );
    source
        .with_deferred_tx(|transaction| {
            persistence_source::publication::request_case_projection_in_transaction(
                transaction,
                "generation-a",
            )
        })
        .unwrap();
    source
        .with_deferred_tx(|transaction| {
            persistence_source::publication::request_case_projection_in_transaction(
                transaction,
                "generation-b",
            )
        })
        .unwrap();
    let repository = persistence_sqlite::repositories::StructureLifecycleRepo::new(&*connection);
    repository
        .complete_source_projection(&case.active.meta.id.0, "source", "generation-a")
        .unwrap();
    assert_eq!(
        persistence_source::publication::case_projection_requested(&source)
            .unwrap()
            .as_deref(),
        Some("generation-b")
    );
    let runtime = CaseProjectionRuntime {
        tasks: Arc::new(TaskManager::new()),
        events: None,
    };
    assert!(recover_pending_case_projections(
        &runtime,
        &app_services::cases::CaseWriteSession::open_existing(
            &(&case.active.case_root).join("app.db")
        )
        .unwrap(),
        &case.active.meta.id.0,
        &case.active.case_root
    )
    .unwrap()
    .is_some());
    for (_, result) in runtime.tasks.wait_all(std::time::Duration::from_secs(30)) {
        result.unwrap();
    }
    assert_eq!(
        repository
            .completed_source_projection(&case.active.meta.id.0, "source")
            .unwrap()
            .as_deref(),
        Some("generation-b")
    );
    assert!(recover_pending_case_projections(
        &runtime,
        &app_services::cases::CaseWriteSession::open_existing(
            &(&case.active.case_root).join("app.db")
        )
        .unwrap(),
        &case.active.meta.id.0,
        &case.active.case_root
    )
    .unwrap()
    .is_none());
}
