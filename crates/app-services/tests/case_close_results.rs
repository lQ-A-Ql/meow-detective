#[path = "support/unified_import_fixture.rs"]
mod unified_import;
use app_services::case_service;
use import_core::import_analysis::ImportAnalysisMode;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, job_repo::JobRepo,
    source_capability_repo::SourceCapabilityRepo, structure_run_repo::StructureRunRepo,
};
use std::sync::{atomic::AtomicBool, Arc};
use structure_runtime::structure_import_service::{
    submit_structure_processing, NativeProcessingSelection, StructureProcessingRequest,
};

#[test]
fn close_cancels_queued_attempt_and_preserves_published_capabilities() {
    let root = tempfile::tempdir().unwrap();
    let evidence = root.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("document.txt"), b"investigation text").unwrap();
    let case = case_service::create_case(root.path(), "Close results", None).unwrap();
    let mut connection = case.write_session().unwrap();
    let job = JobRepo::new(&*connection)
        .create(&case.meta.id.0, "Import")
        .unwrap();
    let config = import_core::import_precheck::prepare_import_source_config_from_path(
        evidence.to_str().unwrap(),
        domain::DataSourcePlatform::Windows,
    )
    .unwrap();
    unified_import::execute_terminal(
        &mut connection,
        &case.meta.id,
        &case.case_root,
        config,
        &job,
        unified_import::ImportSettings {
            cancel: &Arc::new(AtomicBool::new(false)),
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            capabilities:
                &app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
        },
    )
    .unwrap();
    let source = DataSourceRepo::new(&*connection)
        .find_by_case(&case.meta.id)
        .unwrap()
        .remove(0);
    let before = SourceCapabilityRepo::new(&*connection)
        .list_for_case(&case.meta.id.0)
        .unwrap();
    let job = JobRepo::new(&*connection)
        .create(&case.meta.id.0, "Source processing")
        .unwrap();
    let (revision, content) =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
            &*connection,
        )
        .current(&case.meta.id.0, &source.id.0)
        .unwrap();
    let capture =
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    let created = submit_structure_processing(StructureProcessingRequest {
        connection: &mut *connection,
        case_root: &case.case_root,
        capture: &capture,
        job_id: &job,
        request_key: "close-rebuild",
        selection: NativeProcessingSelection::Artifacts,
        max_analysis_workers: Some(1),
    })
    .unwrap();
    JobRepo::new(&*connection)
        .update_progress(&job, 35, "Queued rebuild")
        .unwrap();
    let matrix = app_services::capability_service::derive_capability_matrix(
        &*connection,
        &case.case_root,
        &case.meta.id,
    )
    .unwrap();
    let artifacts = matrix
        .sources
        .iter()
        .find(|row| row.capability == domain::capability::CapabilityKind::Artifacts)
        .unwrap();
    assert_eq!(artifacts.state, domain::capability::CapabilityState::Ready);
    let attempt = artifacts.active_attempt.as_ref().unwrap();
    assert_eq!(attempt.run_id, created.run.key().run_id);
    assert_eq!(
        attempt.attempt_id,
        created.run.registration.owner.attempt_id
    );
    assert_eq!(attempt.progress.as_ref().unwrap().done, 35);
    assert_eq!(
        case_service::mark_open_capabilities_cancelled(&mut connection, &case.meta.id.0).unwrap(),
        1
    );
    assert_eq!(
        StructureRunRepo::new(&*connection)
            .get(created.run.key())
            .unwrap()
            .unwrap()
            .state,
        domain::structure::RunState::Cancelled
    );
    assert_eq!(
        JobRepo::new(&*connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert_eq!(
        SourceCapabilityRepo::new(&*connection)
            .list_for_case(&case.meta.id.0)
            .unwrap(),
        before
    );
    let matrix = app_services::capability_service::derive_capability_matrix(
        &*connection,
        &case.case_root,
        &case.meta.id,
    )
    .unwrap();
    let artifacts = matrix
        .sources
        .iter()
        .find(|row| row.capability == domain::capability::CapabilityKind::Artifacts)
        .unwrap();
    assert_eq!(artifacts.state, domain::capability::CapabilityState::Ready);
    assert!(artifacts.active_attempt.is_none());
}
