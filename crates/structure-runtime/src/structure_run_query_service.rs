mod activity;
mod activity_page;
mod bootstrap_activity;
mod cursor;
mod error;
mod event;
mod event_page;
mod input;
mod page_budget;
mod receipt;
mod run_query;
mod snapshot;
mod target;
mod target_lineage;
mod target_page;

use domain::structure_query::{
    ReceiptRequest, RunEvent, RunInput, RunInputRequest, RunPage, RunPageRequest, RunPageSizing,
    RunRequest, RunSummary, StructureActivity, StructureReceipt, StructureTarget,
};
use source_kernel::active_case::ActiveCase;

pub use error::StructureRunQueryError;

type Result<T> = std::result::Result<T, StructureRunQueryError>;

/// Keep this service for the application session so issued cursors remain available.
#[derive(Default)]
pub struct StructureRunQueryService {
    cursors: cursor::CursorStore,
}

impl StructureRunQueryService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_run(&self, active: &ActiveCase, request: &RunRequest) -> Result<RunSummary> {
        run_query::get_run(active, request)
    }

    pub fn list_targets(
        &self,
        active: &ActiveCase,
        request: &RunPageRequest,
        sizing: RunPageSizing<StructureTarget>,
    ) -> Result<RunPage<StructureTarget>> {
        target_page::list(self, active, request, sizing)
    }

    pub fn list_activities(
        &self,
        active: &ActiveCase,
        request: &RunPageRequest,
        sizing: RunPageSizing<StructureActivity>,
    ) -> Result<RunPage<StructureActivity>> {
        activity_page::list(self, active, request, sizing)
    }

    pub fn list_events(
        &self,
        active: &ActiveCase,
        request: &RunPageRequest,
        sizing: RunPageSizing<RunEvent>,
    ) -> Result<RunPage<RunEvent>> {
        event_page::list(self, active, request, sizing)
    }

    pub fn get_receipt(
        &self,
        active: &ActiveCase,
        request: &ReceiptRequest,
    ) -> Result<StructureReceipt> {
        receipt::get(active, request)
    }

    pub fn get_input(&self, active: &ActiveCase, request: &RunInputRequest) -> Result<RunInput> {
        input::get(active, request)
    }
}
