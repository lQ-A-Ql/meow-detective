mod ranges;
mod selector;
mod spaces;

use domain::structure::{ByteCoverage, NamespaceCoverage, NamespacePageEnd, TargetCoverage};
use transport::dto::{StructureCoverageDetailsDto as Details, StructureCoverageSummaryDto};

use super::{Result, StructureRunQueryError};

pub(crate) fn project(coverage: &TargetCoverage) -> Result<StructureCoverageSummaryDto> {
    coverage.validate().map_err(|_| invalid())?;
    let complete = coverage.is_complete().map_err(|_| invalid())?;
    let summary = StructureCoverageSummaryDto {
        complete,
        has_proven_portion: coverage.has_proven_portion().map_err(|_| invalid())?,
        coverage: match coverage {
            TargetCoverage::Bytes(value) => bytes(value)?,
            TargetCoverage::Namespace(value) => namespace(value, complete)?,
            TargetCoverage::Keys(value) => spaces::keys(value),
            TargetCoverage::Events(value) => spaces::events(value),
            TargetCoverage::Runtime(value) => spaces::runtime(value),
            TargetCoverage::Unresolved(value) => Details::Unresolved {
                selector: selector::project(value)?,
                selector_json: serde_json::to_string(value).map_err(|_| invalid())?,
            },
        },
    };
    summary.validate().map_err(|_| invalid())?;
    Ok(summary)
}

fn bytes(value: &ByteCoverage) -> Result<Details> {
    Ok(Details::Bytes {
        target_size: value.target_size.to_string(),
        requested_bytes: byte_total(&value.requested)?,
        verified_bytes: value.verified_bytes().map_err(|_| invalid())?.to_string(),
        native_hole_bytes: value
            .native_hole_bytes()
            .map_err(|_| invalid())?
            .to_string(),
        unknown_bytes: byte_total(&value.unknown)?,
        unreadable_bytes: byte_total(&value.unreadable)?,
        requested: value.requested.iter().map(ranges::byte).collect(),
        verified: value.verified.iter().map(ranges::byte).collect(),
        native_holes: value.native_holes.iter().map(ranges::byte).collect(),
        unknown: value.unknown.iter().map(ranges::byte).collect(),
        unreadable: value.unreadable.iter().map(ranges::byte).collect(),
    })
}

fn byte_total(ranges: &[domain::structure::ByteRange]) -> Result<String> {
    ranges
        .iter()
        .try_fold(0u64, |total, range| {
            total.checked_add(range.length()).ok_or_else(invalid)
        })
        .map(|total| total.to_string())
}

fn namespace(value: &NamespaceCoverage, complete: bool) -> Result<Details> {
    let (verified_pages, observed_pages, eof_witness_sha256, next_cursor) = match &value.manifest {
        Some(manifest) => (
            manifest.page_count,
            manifest.page_count,
            manifest.eof_witness_sha256.clone(),
            None,
        ),
        None => {
            let (eof, cursor) = match value.pages.last() {
                Some(page) if page.verified => match &page.end {
                    NamespacePageEnd::Eof { witness_sha256 } => {
                        (Some(witness_sha256.clone()), None)
                    }
                    NamespacePageEnd::More { cursor } => (None, Some(cursor.clone())),
                },
                _ => (None, None),
            };
            (
                value.pages.iter().filter(|page| page.verified).count() as u64,
                value.pages.len() as u64,
                eof,
                cursor,
            )
        }
    };
    Ok(Details::Namespace {
        context: ranges::context(&value.context),
        root_id: value.root_id.clone(),
        query_sha256: value.query_sha256.clone(),
        ordering_id: value.ordering_id.clone(),
        verified_objects: value.verified_objects().map_err(|_| invalid())?.to_string(),
        verified_pages: verified_pages.to_string(),
        observed_pages: observed_pages.to_string(),
        verified_eof: complete,
        eof_witness_sha256,
        next_cursor,
    })
}

fn invalid() -> StructureRunQueryError {
    StructureRunQueryError::InvalidStoredRecord
}

#[cfg(test)]
#[path = "../../tests/unit/structure_coverage_summary.rs"]
mod tests;
