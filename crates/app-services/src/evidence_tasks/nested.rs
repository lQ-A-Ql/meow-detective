use super::{EvidenceTaskError, EvidenceTaskPlan};
use domain::evidence_task::{EvidenceTaskResult, TaskInputIdentity};
use std::sync::{atomic::AtomicBool, Arc};

pub fn execute_nested(
    root: &std::path::Path,
    case: &domain::CaseId,
    plan: &EvidenceTaskPlan,
    capabilities: &dyn structure_runtime::structure_runtime::RuntimeCapabilityPort,
    conn: &mut persistence_sqlite::CaseWriteSession,
    cancel: &Arc<AtomicBool>,
    request: &domain::evidence_task::NestedImportRequest,
) -> Result<EvidenceTaskResult, EvidenceTaskError> {
    let TaskInputIdentity::Source {
        input_fingerprint, ..
    } = &plan.task.input
    else {
        return Err(EvidenceTaskError::InvalidState(
            "Nested input is not source bound",
        ));
    };
    let prepared = crate::evidence::register_fixed_vhd_range(
        conn,
        root,
        case,
        &request.file_ref,
        input_fingerprint,
        cancel,
    )?;
    let mut result = prepared.result;
    let prepared_probe = prepared.probe;
    let (source, storage) = nested_source(case, conn, &result.derived_data_source_id)?;
    if storage.import_state == "ready" {
        result.import_state = "ready".into();
        result.import_job_id = Some(plan.task.task_id.clone());
        return Ok(EvidenceTaskResult::NestedImport(result));
    }
    let platform = storage
        .platform
        .parse::<domain::DataSourcePlatform>()
        .map_err(|error| {
            EvidenceTaskError::InvalidInput(format!("Derived source platform is invalid: {error}"))
        })?;
    let mut config = import_core::pipeline::ImportSourceConfig::for_nested_range(&source, platform);
    config.prepared_probe = prepared_probe;
    let job = domain::JobId(plan.task.task_id.clone());
    let run = structure_runtime::intake::submit_structure_import_for_task(
        structure_runtime::intake::StructureImportRequest {
            connection: &mut *conn,
            case_root: root,
            case_id: case,
            job_id: &job,
            client_request_key: &job.0,
            sources: vec![config],
            evidence_set: None,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
        },
        &job.0,
    )
    .map_err(structure_runtime::runs::StructureRunControlError::from)?;
    let state = structure_runtime::runs::execute_and_publish(
        structure_runtime::runs::StructureRunExecution {
            connection: &mut *conn,
            case_root: root,
            active_case_id: case,
            owner: &run.run.registration.owner,
            cancel,
            capabilities,
        },
        None,
        || {},
    )?;
    result.import_state = match state {
        domain::structure::RunState::Succeeded => "ready",
        domain::structure::RunState::Partial => "partial",
        domain::structure::RunState::Cancelled => {
            return Err(EvidenceTaskError::Cancelled);
        }
        _ => return Err(EvidenceTaskError::InvalidState("Nested import failed")),
    }
    .into();
    result.import_job_id = Some(plan.task.task_id.clone());
    Ok(EvidenceTaskResult::NestedImport(result))
}

fn nested_source(
    case: &domain::CaseId,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source_id: &str,
) -> Result<
    (
        domain::DataSource,
        persistence_sqlite::repositories::DataSourceStorage,
    ),
    EvidenceTaskError,
> {
    let repository = persistence_sqlite::repositories::DataSourceRepo::new(connection);
    let source = repository
        .find_by_case(case)?
        .into_iter()
        .find(|source| source.id.0 == source_id)
        .ok_or(EvidenceTaskError::NotFound)?;
    let storage = repository
        .find_storage(&source.id)?
        .ok_or(EvidenceTaskError::NotFound)?;
    Ok((source, storage))
}
