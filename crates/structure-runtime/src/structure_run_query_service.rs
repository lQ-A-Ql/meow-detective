mod bootstrap_activity;
pub(crate) mod coverage_summary;
mod cursor;
mod error;
pub mod goal_diagnostic;
mod input;
mod mapping;
mod pagination;
mod query;
mod receipt;
mod snapshot;
mod target_lineage;

use source_kernel::active_case::ActiveCase;
use transport::dto::{
    StructureActivityPageDto, StructureReceiptDto, StructureReceiptRequestDto,
    StructureRunEventPageDto, StructureRunInputDto, StructureRunInputRequestDto,
    StructureRunPageRequestDto, StructureRunRequestDto, StructureRunSummaryDto,
    StructureTargetPageDto,
};

pub use error::StructureRunQueryError;
pub use mapping::run_state as project_run_state;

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

    pub fn get_run(
        &self,
        active: &ActiveCase,
        request: &StructureRunRequestDto,
    ) -> Result<StructureRunSummaryDto> {
        query::get_run(active, request)
    }

    pub fn list_targets(
        &self,
        active: &ActiveCase,
        request: &StructureRunPageRequestDto,
    ) -> Result<StructureTargetPageDto> {
        query::list_targets(self, active, request)
    }

    pub fn list_activities(
        &self,
        active: &ActiveCase,
        request: &StructureRunPageRequestDto,
    ) -> Result<StructureActivityPageDto> {
        query::list_activities(self, active, request)
    }

    pub fn list_events(
        &self,
        active: &ActiveCase,
        request: &StructureRunPageRequestDto,
    ) -> Result<StructureRunEventPageDto> {
        query::list_events(self, active, request)
    }

    pub fn get_receipt(
        &self,
        active: &ActiveCase,
        request: &StructureReceiptRequestDto,
    ) -> Result<StructureReceiptDto> {
        receipt::get(active, request)
    }

    pub fn get_input(
        &self,
        active: &ActiveCase,
        request: &StructureRunInputRequestDto,
    ) -> Result<StructureRunInputDto> {
        input::get(active, request)
    }
}
