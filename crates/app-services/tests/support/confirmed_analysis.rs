use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::RunState, CaseId, DataSourceId};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, job_repo::JobRepo,
    source_capability_repo::SourceCapabilityRepo, source_revision_repo::SourceRevisionRepo,
    structure_receipt_repo::StructureReceiptRepo,
};

pub fn artifacts(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    cancel: &Arc<AtomicBool>,
) -> import_core::native_processing_service::NativeProcessingResult {
    if let Some(receipt_id) = SourceCapabilityRepo::new(connection)
        .get(&case.0, &source.0, "artifacts")
        .unwrap()
        .and_then(|row| row.result_receipt_id)
    {
        let receipt = StructureReceiptRepo::new(connection)
            .confirmed_snapshot(&case.0, &receipt_id)
            .unwrap()
            .unwrap();
        let result = persistence_source::analysis_results::read_analysis_result(
            root,
            &receipt.source_revision,
            &receipt_id,
        )
        .unwrap();
        return serde_json::from_value(result.output).unwrap();
    }
    let capture = if DataSourceRepo::new(connection)
        .find_storage(source)
        .unwrap()
        .is_some_and(|storage| !matches!(storage.import_state.as_str(), "ready" | "ready_metadata"))
    {
        catalog(connection, root, case, source, cancel).capture
    } else {
        let (revision, content) = SourceRevisionRepo::new(connection)
            .current(&case.0, &source.0)
            .unwrap();
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap()
    };
    let job = JobRepo::new(connection)
        .create(&case.0, "Confirm artifact analysis")
        .unwrap();
    let created = structure_runtime::structure_import_service::submit_structure_processing(
        structure_runtime::structure_import_service::StructureProcessingRequest {
            connection,
            case_root: root,
            capture: &capture,
            job_id: &job,
            request_key: &format!("confirm-artifacts:{}", job.0),
            selection:
                structure_runtime::structure_import_service::NativeProcessingSelection::Artifacts,
            max_analysis_workers: Some(1),
        },
    )
    .unwrap();
    finish(
        connection,
        root,
        case,
        source,
        cancel,
        &capture,
        &created.run.registration.owner,
    )
}

pub fn catalog(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    cancel: &Arc<AtomicBool>,
) -> import_core::native_catalog_service::CatalogBuildResult {
    let source_record = DataSourceRepo::new(connection)
        .find_by_id(case, source)
        .unwrap()
        .unwrap();
    let platform = domain::DataSourcePlatform::from_storage_str(
        DataSourceRepo::new(connection)
            .find_storage(source)
            .unwrap()
            .as_ref()
            .map(|storage| storage.platform.as_str()),
    )
    .unwrap();
    let job = JobRepo::new(connection)
        .create(&case.0, "Publish source catalog")
        .unwrap();
    import_core::native_catalog_service::build_native_catalog(
        import_core::native_catalog_service::NativeCatalogRequest {
            connection,
            case_id: case,
            case_root: root,
            source: &source_record,
            job_id: &job,
            import_config: import_core::import_precheck::prepare_import_source_config_with_kind(
                source_record.source_path.to_str().unwrap(),
                platform,
                None,
                Some(source_record.kind.clone()),
            )
            .unwrap(),
            input_policy: import_core::native_catalog_service::CatalogInputPolicy::Observe(
                domain::structure::AcquisitionId::new(source.0.clone()).unwrap(),
            ),
            cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        },
    )
    .unwrap()
}

fn finish(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    cancel: &Arc<AtomicBool>,
    capture: &domain::structure::SourceCaptureRef,
    owner: &domain::structure::RunOwner,
) -> import_core::native_processing_service::NativeProcessingResult {
    let state = structure_runtime::structure_run_control_service::execute_and_publish(
        structure_runtime::structure_run_service::StructureRunExecution {
            connection,
            case_root: root,
            active_case_id: case,
            owner,
            cancel,
            capabilities:
                &app_services::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
        },
        None,
        || {},
    )
    .unwrap();
    assert!(matches!(state, RunState::Succeeded | RunState::Partial));
    let capability = SourceCapabilityRepo::new(connection)
        .get(&case.0, &source.0, "artifacts")
        .unwrap()
        .unwrap();
    let id = capability.result_receipt_id.unwrap();
    let receipt = StructureReceiptRepo::new(connection)
        .confirmed_snapshot(&case.0, &id)
        .unwrap()
        .unwrap();
    let result =
        persistence_source::analysis_results::read_analysis_result(root, &capture.source, &id)
            .unwrap();
    assert_eq!(result.receipt, receipt);
    serde_json::from_value(result.output).unwrap()
}
