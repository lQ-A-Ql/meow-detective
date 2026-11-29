use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use crate::import_analysis::ImportAnalysisMode;
pub use crate::import_group_gate::{ImportGroupGateError, ImportGroupLease};
use crate::import_pipeline::ImportEventSink;
use crate::import_precheck::ImportSourceConfig;
use transport::CommandError;

mod completion;
mod execution;
mod submission;
pub use execution::run_source_import;
pub use submission::{submit, ImportSubmission, ImportSubmissionEvents};

const IMPORT_GROUP_WAIT_TIMEOUT: Duration = Duration::from_secs(300);

pub fn acquire_import_group_slot(
    case_id: &str,
    cancel_token: &AtomicBool,
) -> Result<ImportGroupLease, ImportGroupGateError> {
    crate::import_group_gate::global_import_group_gate().acquire(
        case_id,
        cancel_token,
        IMPORT_GROUP_WAIT_TIMEOUT,
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImportOutcome {
    Completed(String),
    Cancelled(String),
}

pub struct SourceImportRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_id: &'a domain::CaseId,
    pub case_root: &'a std::path::Path,
    pub job_id: &'a domain::JobId,
    pub import_config: ImportSourceConfig,
    pub scheduling: crate::import_scheduler::ImportSchedulingPolicy,
    pub analysis_mode: ImportAnalysisMode,
    pub defer_linux_artifacts: bool,
    pub cancel_token: &'a Arc<AtomicBool>,
    pub event_sink: Option<&'a dyn ImportEventSink>,
}

pub struct SingleImportRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_id: &'a domain::CaseId,
    pub case_root: &'a std::path::Path,
    pub job_id: &'a domain::JobId,
    pub import_config: ImportSourceConfig,
    pub max_import_workers: Option<usize>,
    pub max_analysis_workers: Option<usize>,
    pub analysis_mode: ImportAnalysisMode,
    pub cancel_token: &'a Arc<AtomicBool>,
    pub event_sink: Option<&'a dyn ImportEventSink>,
}

#[tracing::instrument(skip_all, fields(case_id = %request.case_id.0, job_id = %request.job_id.0))]
pub fn run_single_import(request: SingleImportRequest<'_>) -> Result<ImportOutcome, CommandError> {
    let repo = persistence_sqlite::repositories::job_repo::JobRepo::new(request.connection);
    let group = acquire_import_group_slot(&request.case_id.0, request.cancel_token);
    let _group = match group {
        Ok(lease) => lease,
        Err(error) => {
            let error = match error {
                ImportGroupGateError::Cancelled => CommandError::cancelled("Import cancelled"),
                ImportGroupGateError::TimedOut => {
                    CommandError::timeout("Import group admission timed out")
                }
            };
            return completion::finish(&repo, request.job_id, request.cancel_token, Err(error));
        }
    };
    let scheduling = crate::import_scheduler::ImportSchedulingPolicy::for_workload(
        crate::import_scheduler::ImportWorkload::SingleSource,
        request.max_import_workers,
        request.max_analysis_workers,
    );
    run_source_import(SourceImportRequest {
        connection: request.connection,
        case_id: request.case_id,
        case_root: request.case_root,
        job_id: request.job_id,
        import_config: request.import_config,
        scheduling,
        analysis_mode: request.analysis_mode,
        defer_linux_artifacts: false,
        cancel_token: request.cancel_token,
        event_sink: request.event_sink,
    })
}

#[cfg(test)]
#[path = "../tests/unit/import_job_coordinator.rs"]
mod tests;
