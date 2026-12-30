mod cancellation;
mod error;
mod metadata;
mod planning;
pub(crate) mod publication;
mod queued_cancellation;
mod recovery;
mod recovery_errors;
mod recovery_failure;
mod regeneration;
mod retry;
mod retry_publication;
mod schedule;
mod source_retirement;
mod start;
mod storage;
mod worker;

use std::sync::Arc;

use domain::{
    structure::RunReference,
    structure_query::{CancelRunRequest, PlanRunRequest, RetryRunRequest, RunRequest, RunSummary},
};
use persistence_sqlite::{repositories::RunRecord, CaseWriteSession};
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskManager;

use crate::structure_runtime::RuntimeCapabilityPort;

pub use cancellation::cancel_owned_run;
pub use error::StructureRunControlError;
pub use recovery::recover_case_runs;
pub use schedule::{
    owned as schedule_owned_run, OwnedRunSchedule, RunScheduleResult, RunTaskDispatch,
};
pub use source_retirement::cancel_source_runs;
pub use worker::{
    execute_and_publish, execute_and_publish_with_timeout, publish as publish_job_outcome,
};

type Result<T> = std::result::Result<T, StructureRunControlError>;

pub struct StructureRunControlService {
    tasks: Arc<TaskManager>,
    capabilities: Arc<dyn RuntimeCapabilityPort>,
}

impl StructureRunControlService {
    pub fn new(tasks: Arc<TaskManager>, capabilities: Arc<dyn RuntimeCapabilityPort>) -> Self {
        Self {
            tasks,
            capabilities,
        }
    }

    pub fn plan(&self, active: &ActiveCase, request: &PlanRunRequest) -> Result<RunSummary> {
        planning::plan(active, request)
    }

    pub fn schedule_owned(&self, request: OwnedRunSchedule<'_>) -> Result<RunScheduleResult> {
        schedule::owned(&self.tasks, request)
    }

    pub fn start(&self, active: &ActiveCase, request: &RunRequest) -> Result<RunReference> {
        start::start(self, active, request)
    }

    pub fn start_with_capabilities(
        &self,
        active: &ActiveCase,
        request: &RunRequest,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunReference> {
        start::start_with_capabilities(self, active, request, capabilities)
    }

    pub fn cancel(&self, active: &ActiveCase, request: &CancelRunRequest) -> Result<RunSummary> {
        self.cancel_with_capabilities(active, request, Arc::clone(&self.capabilities))
    }

    pub fn cancel_with_capabilities(
        &self,
        active: &ActiveCase,
        request: &CancelRunRequest,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunSummary> {
        self.cancel_with_capability_resolver(active, request, |_, _| Ok(capabilities))
    }

    /// Let the application select the run's lifecycle using the same session and
    /// persisted owner that cancellation will use.
    pub fn cancel_with_capability_resolver(
        &self,
        active: &ActiveCase,
        request: &CancelRunRequest,
        resolve: impl FnOnce(&CaseWriteSession, &RunRecord) -> Result<Arc<dyn RuntimeCapabilityPort>>,
    ) -> Result<RunSummary> {
        cancellation::cancel(self, active, request, resolve)
    }

    pub fn retry(&self, active: &ActiveCase, request: &RetryRunRequest) -> Result<RunReference> {
        self.retry_with_capabilities(active, request, Arc::clone(&self.capabilities))
    }

    pub fn retry_with_capabilities(
        &self,
        active: &ActiveCase,
        request: &RetryRunRequest,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<RunReference> {
        retry::retry(self, active, request, capabilities)
    }
}
