mod primitives;
mod selectors;
mod spaces;

use super::{StructureCoverageDetailsDto as Coverage, StructureCoverageSummaryDto};
use crate::dto::structure_run::{
    validation::{self, DtoResult},
    StructureRunDtoError, MAX_STRUCTURE_RUN_PAGE_BYTES,
};

fn invalid() -> StructureRunDtoError {
    StructureRunDtoError::InvalidJson("coverageSummary")
}

pub(super) fn validate(summary: &StructureCoverageSummaryDto) -> DtoResult {
    if serde_json::to_vec(summary).map_err(|_| invalid())?.len()
        > MAX_STRUCTURE_RUN_PAGE_BYTES as usize
    {
        return Err(invalid());
    }
    let (complete, proven) = match &summary.coverage {
        value @ Coverage::Bytes { .. } => spaces::bytes(value)?,
        value @ Coverage::Namespace { .. } => spaces::namespace(value)?,
        value @ Coverage::Keys { .. } => spaces::keys(value)?,
        value @ Coverage::Events { .. } => spaces::events(value)?,
        value @ Coverage::Runtime { .. } => spaces::runtime(value)?,
        Coverage::Unresolved {
            selector,
            selector_json,
        } => {
            validation::json_object(
                selector_json,
                "selectorJson",
                MAX_STRUCTURE_RUN_PAGE_BYTES as usize,
            )?;
            selectors::validate(selector)?;
            (false, false)
        }
    };
    if summary.complete != complete || summary.has_proven_portion != proven {
        return Err(invalid());
    }
    Ok(())
}
