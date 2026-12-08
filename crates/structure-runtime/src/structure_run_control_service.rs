mod cancellation;
mod error;
mod metadata;
mod planning;
pub(crate) mod publication;
mod recovery;
mod retry;
mod source_retirement;
mod start;
mod worker;

use std::sync::Arc;

use domain::{
    structure::RunReference,
    structure_query::{CancelRunRequest, PlanRunRequest, RetryRunRequest, RunRequest, RunSummary},
};
use source_kernel::{active_case::ActiveCase, task_runtime::TaskManager};

use crate::structure_runtime::RuntimeCapabilityPort;

pub use error::StructureRunControlError;
pub use recovery::recover_case_runs;
pub use source_retirement::cancel_source_runs;
pub use start::{registration_failed, schedule_owned_run};
pub use worker::{execute_and_publish, publish as publish_job_outcome};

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
        cancellation::cancel(self, active, request, capabilities)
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
