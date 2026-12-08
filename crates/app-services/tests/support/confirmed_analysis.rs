use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::RunState, CaseId, DataSourceId};
use persistence_sqlite::repositories::{
    job_repo::JobRepo, source_capability_repo::SourceCapabilityRepo,
    source_revision_repo::SourceRevisionRepo, structure_receipt_repo::StructureReceiptRepo,
};

pub fn artifacts(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    cancel: &Arc<AtomicBool>,
) -> import_core::native_processing_service::NativeProcessingResult {
    let (revision, content) = SourceRevisionRepo::new(connection)
        .current(&case.0, &source.0)
        .unwrap();
    let capture =
        domain::structure::SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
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
    let state = structure_runtime::structure_run_control_service::execute_and_publish(
        structure_runtime::structure_run_service::StructureRunExecution {
            connection,
            case_root: root,
            active_case_id: case,
            owner: &created.run.registration.owner,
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
