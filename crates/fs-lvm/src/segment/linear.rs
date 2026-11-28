use crate::error::{LvmError, Result};
use crate::metadata::SegmentMeta;
use crate::read_plan::{MappingBudget, NativeLvRange};

use super::area::map_area_range;
use super::{MapContext, MappingResult, PreparedSegment, TracedLvExtent};

pub(super) fn build_linear(
    context: &MapContext<'_>,
    segment: &PreparedSegment<'_>,
    requested: NativeLvRange,
    budget: &mut MappingBudget,
) -> MappingResult<Vec<TracedLvExtent>> {
    map_area_range(
        context,
        &segment.metadata.areas[0],
        requested.start,
        requested.start - segment.range.start,
        requested.length,
        budget,
    )
}

pub(super) fn validate_linear(segment: &SegmentMeta) -> Result<()> {
    if segment.areas.len() != 1 {
        let message = if segment.areas.is_empty() {
            "linear segment has no data areas".to_string()
        } else {
            format!(
                "linear segment expected 1 data area but found {}",
                segment.areas.len()
            )
        };
        return Err(LvmError::MetadataParseError { line: 0, message });
    }

    Ok(())
}
