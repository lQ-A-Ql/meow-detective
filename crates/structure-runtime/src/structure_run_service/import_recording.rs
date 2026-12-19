use std::time::Instant;

use domain::error::ServiceErrorCategory;
use domain::import::benchmark::ImportBenchmarkState;
use domain::structure::{RunState, StructureSubmission};
use import_core::catalog::source_import_operation_id;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;
use source_kernel::storage::record_step;
use source_kernel::storage::CaseStepInput;

use super::{StructureRunExecution, StructureRunServiceError};

pub(super) fn finish(
    execution: &mut StructureRunExecution<'_>,
    submission: &StructureSubmission,
    job_id: Option<&str>,
    started: Instant,
    process: Option<source_kernel::resources::ProcessCounterSnapshot>,
    mut outcome: Result<RunState, StructureRunServiceError>,
) -> Result<RunState, StructureRunServiceError> {
    let Some(options) = &submission.import_options else {
        return outcome;
    };
    let job_id = job_id.ok_or(StructureRunServiceError::InvalidRequest)?;
    let profiler = execution.capabilities.import_profiler();
    if let Some(profiler) = &profiler {
        if let Some(error) = profiler.output_error() {
            outcome = Err(error.into());
        }
        let state = match &outcome {
            Ok(RunState::Cancelled) => ImportBenchmarkState::Cancelled,
            Ok(RunState::Succeeded | RunState::Partial) => ImportBenchmarkState::Completed,
            _ => ImportBenchmarkState::Failed,
        };
        let elapsed = started.elapsed();
        let usage = process
            .expect("profiled import workflow retains its initial process counters")
            .usage_until(
                source_kernel::resources::ProcessCounterSnapshot::capture(),
                elapsed,
            );
        profiler.record_workflow(elapsed, state, usage);
        if let Some(error) = profiler.output_error() {
            outcome = Err(error.into());
        }
    }
    let success = matches!(&outcome, Ok(RunState::Succeeded | RunState::Partial));
    let error_code = match &outcome {
        Ok(RunState::Cancelled) => Some("CANCELLED".to_owned()),
        Ok(RunState::Failed | RunState::Interrupted) => {
            source_failure_code(execution, submission, job_id)?
        }
        Err(error) => error.code().map(str::to_owned),
        Ok(RunState::Succeeded | RunState::Partial) => None,
        _ => return Err(StructureRunServiceError::InvalidRequest),
    };
    let parameters = serde_json::to_string(&serde_json::json!({
        "runId":execution.owner.key.run_id,
        "attemptId":execution.owner.attempt_id,
        "jobId":job_id,
        "import":options,
    }))?;
    record_step(
        execution.connection,
        execution.case_root,
        CaseStepInput {
            case_id: &submission.case_id,
            step_kind: "import",
            params_json: &parameters,
            duration_ms: started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32,
            success,
            error_code: error_code.as_deref(),
        },
    )?;
    outcome
}

fn source_failure_code(
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
    job_id: &str,
) -> Result<Option<String>, StructureRunServiceError> {
    let options = submission
        .import_options
        .as_ref()
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    let repository = StorageControlRepo::new(execution.connection);
    for source in &options.sources {
        let id = source_import_operation_id(
            &domain::DataSourceId(source.source_id.clone()),
            &domain::JobId(job_id.into()),
        );
        if let Some(operation) = repository.find_operation(&id)? {
            if matches!(
                operation.state,
                StorageOperationState::Failed | StorageOperationState::Cancelled
            ) && operation.last_error_code.is_some()
            {
                return Ok(operation.last_error_code);
            }
        }
    }
    Ok(None)
}
