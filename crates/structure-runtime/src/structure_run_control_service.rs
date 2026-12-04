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

use source_kernel::{active_case::ActiveCase, task_runtime::TaskManager};
use transport::dto::{
    StructureRunCancelRequestDto, StructureRunRequestDto, StructureRunRetryRequestDto,
    StructureRunSubmissionDto, StructureRunSubmissionResultDto, StructureRunSummaryDto,
};

use crate::structure_runtime::RuntimeCapabilityPort;

pub use error::StructureRunControlError;
pub use recovery::recover_case_runs;
pub use source_retirement::cancel_source_runs;
pub use start::{registration_failed, schedule_owned_run};
pub use worker::{execute_and_publish, publish as publish_job_outcome, publish_terminal};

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

    pub fn plan(
        &self,
        active: &ActiveCase,
        request: &StructureRunSubmissionDto,
    ) -> Result<StructureRunSummaryDto> {
        planning::plan(active, request)
    }

    pub fn start(
        &self,
        active: &ActiveCase,
        request: &StructureRunRequestDto,
    ) -> Result<StructureRunSubmissionResultDto> {
        start::start(self, active, request)
    }

    pub fn cancel(
        &self,
        active: &ActiveCase,
        request: &StructureRunCancelRequestDto,
    ) -> Result<StructureRunSummaryDto> {
        cancellation::cancel(self, active, request)
    }

    pub fn retry(
        &self,
        active: &ActiveCase,
        request: &StructureRunRetryRequestDto,
    ) -> Result<StructureRunSubmissionResultDto> {
        self.retry_with_capabilities(active, request, Arc::clone(&self.capabilities))
    }

    pub fn retry_with_capabilities(
        &self,
        active: &ActiveCase,
        request: &StructureRunRetryRequestDto,
        capabilities: Arc<dyn RuntimeCapabilityPort>,
    ) -> Result<StructureRunSubmissionResultDto> {
        retry::retry(self, active, request, capabilities)
    }
}
