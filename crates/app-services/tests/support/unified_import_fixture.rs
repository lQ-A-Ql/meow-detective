#![allow(dead_code)]

use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::RunState, CaseId, JobId};
use import_core::pipeline::ImportSourceConfig;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::JobSummaryRow;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::RuntimeCapabilityPort;

pub struct ImportSettings<'a> {
    pub cancel: &'a Arc<AtomicBool>,
    pub max_import_workers: Option<usize>,
    pub max_analysis_workers: Option<usize>,
    pub analysis_mode: ImportAnalysisMode,
    pub capabilities: &'a dyn RuntimeCapabilityPort,
}

pub fn execute(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_id: &CaseId,
    case_root: &Path,
    config: ImportSourceConfig,
    job_id: &JobId,
    settings: ImportSettings<'_>,
) -> DbResult<JobSummaryRow> {
    let outcome = execute_terminal(connection, case_id, case_root, config, job_id, settings)?;
    if outcome.state != RunState::Succeeded {
        let goals = persistence_sqlite::repositories::StructureRunRepo::new(connection)
            .goal_results(&outcome.owner.key, &outcome.owner.attempt_id)
            .map_err(|error| DbError::System(error.to_string()))?;
        let processing = processing_diagnostics(connection, case_root, &outcome.owner)?;
        return Err(DbError::System(format!(
            "unified import run {} ended with {:?}: {goals:?}; {processing:?}",
            outcome.owner.key.run_id, outcome.state,
        )));
    }
    Ok(outcome.job)
}

fn processing_diagnostics(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    owner: &domain::structure::RunOwner,
) -> DbResult<Vec<serde_json::Value>> {
    use persistence_sqlite::repositories::RunPageRequest;
    use persistence_sqlite::repositories::StructureRunRepo;
    let page = StructureRunRepo::new(connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .map_err(|error| DbError::System(error.to_string()))?;
    let mut outputs = Vec::new();
    for row in page.entries {
        if row
            .registration
            .definition
            .pointer("/work/adapterId")
            .and_then(serde_json::Value::as_str)
            != Some("native-processing")
        {
            continue;
        }
        let definition: structure_runtime::structure_runtime::ActivityDefinition =
            serde_json::from_value(row.registration.definition)
                .map_err(|error| DbError::System(error.to_string()))?;
        if let (Some(capture), Some(receipt)) = (
            definition.subject.source(),
            row.registration.activity.output_receipt.as_deref(),
        ) {
            let stored = persistence_source::analysis_results::read_analysis_result(
                case_root,
                &capture.source,
                receipt,
            )
            .map_err(|error| DbError::System(error.to_string()))?;
            outputs.push(serde_json::json!({
                "operation":definition.work.operation_id,
                "counts":stored.output.get("counts"),
                "diagnostics":stored.output.get("diagnostics"),
            }));
        }
    }
    Ok(outputs)
}

pub struct ImportOutcome {
    pub owner: domain::structure::RunOwner,
    pub state: RunState,
    pub job: JobSummaryRow,
}

pub fn execute_terminal(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_id: &CaseId,
    case_root: &Path,
    config: ImportSourceConfig,
    job_id: &JobId,
    settings: ImportSettings<'_>,
) -> DbResult<ImportOutcome> {
    JobRepo::new(connection).start(job_id)?;
    let created = submit_structure_import(StructureImportRequest {
        connection,
        case_root,
        case_id,
        job_id,
        client_request_key: job_id.0.as_str(),
        sources: vec![config],
        evidence_set: None,
        max_import_workers: settings.max_import_workers,
        max_analysis_workers: settings.max_analysis_workers,
        analysis_mode: settings.analysis_mode,
    })
    .map_err(|error| DbError::System(error.to_string()))?;
    let owner = &created.run.registration.owner;
    let state = execute_structure_run(StructureRunExecution {
        connection,
        case_root,
        active_case_id: case_id,
        owner,
        cancel: settings.cancel,
        capabilities: settings.capabilities,
    })
    .map_err(|error| DbError::System(error.to_string()))?;
    publish_import_outcome(connection, case_root, owner, state)
        .map_err(|error| DbError::System(error.to_string()))?;
    let job = JobRepo::new(connection)
        .find_by_id(job_id)?
        .ok_or_else(|| DbError::System("unified import job is missing".into()))?;
    Ok(ImportOutcome {
        owner: owner.clone(),
        state,
        job,
    })
}
