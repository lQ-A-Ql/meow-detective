use app_services::cases as case_service;
use app_services::import as post_import_service;
use domain::DataSourcePlatform;
use import_core::pipeline as import_precheck;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use source_kernel::task_runtime::TaskManager;
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

#[path = "support/unified_import_fixture.rs"]
mod unified_import_fixture;

#[test]
fn managed_linux_artifact_task_publishes_evidence_facts_after_catalog_import() {
    let root = tempfile::tempdir().unwrap();
    let evidence = root.path().join("evidence");
    std::fs::create_dir_all(evidence.join("etc")).unwrap();
    std::fs::write(evidence.join("etc/hostname"), b"fixture-host\n").unwrap();
    std::fs::write(
        evidence.join("etc/os-release"),
        b"NAME=FixtureLinux\nVERSION_ID=1\n",
    )
    .unwrap();
    let active = case_service::create_case(root.path(), "Linux facts", None).unwrap();
    let source_id = active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let job = JobRepo::new(connection).create(&active.meta.id.0, "facts import")?;
            let config = import_precheck::prepare_import_source_config_from_path(
                &evidence.to_string_lossy(),
                DataSourcePlatform::Linux,
            )
            .unwrap();
            unified_import_fixture::execute(
                connection,
                &active.meta.id,
                &active.case_root,
                config,
                &job,
                unified_import_fixture::ImportSettings {
                    max_import_workers: Some(1),
                    max_analysis_workers: Some(1),
                    analysis_mode: ImportAnalysisMode::MetadataOnly,
                    cancel: &Arc::new(AtomicBool::new(false)),
                    capabilities: &app_services::import::StructureRunCapabilityPort::ordinary(),
                },
            )
            .unwrap();
            Ok(DataSourceRepo::new(connection)
                .find_by_case(&active.meta.id)?
                .remove(0)
                .id)
        })
        .unwrap();
    let runtime = post_import_service::PostImportRuntime {
        tasks: Arc::new(TaskManager::new()),
        capabilities: Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
        events: None,
    };
    assert_eq!(
        post_import_service::enqueue_case_pending(
            &runtime,
            &mut app_services::cases::CaseWriteSession::open_existing(
                &(&active.case_root).join("app.db")
            )
            .unwrap(),
            &active.meta.id,
            &active.case_root,
        )
        .unwrap(),
        0
    );
    assert!(matches!(
        post_import_service::retry_capability(
            &runtime,
            &mut app_services::cases::CaseWriteSession::open_existing(
                &(&active.case_root).join("app.db")
            )
            .unwrap(),
            &active.meta.id,
            &active.case_root,
            &source_id.0,
            post_import_service::ExecutableCapability::Artifacts,
        )
        .unwrap(),
        post_import_service::RetryOutcome::Accepted
    ));
    let completed = runtime.tasks.wait_all(Duration::from_secs(30));
    assert!(!completed.is_empty());
    for (_, result) in completed {
        result.unwrap();
    }
    assert_eq!(runtime.tasks.task_count_for_case(&active.meta.id.0), 0);
    active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let source = persistence_source::SourceReadSession::open_registered(
                connection,
                &active.case_root,
                &source_id,
            )?;
            let facts = analysis_core::linux_evidence_facts::load_persisted_linux_evidence_facts(
                &source, &source_id,
            )
            .unwrap();
            assert_eq!(facts.hostname.as_deref(), Some("fixture-host"));
            Ok(())
        })
        .unwrap();
    assert_eq!(
        std::fs::read(evidence.join("etc/hostname")).unwrap(),
        b"fixture-host\n"
    );
}
