use crate::error::LvmError;
use crate::read_plan::NativeLvRange;

use super::{math::checked_add, MappingResult, TracedLvExtent};

pub(super) fn intersect_ranges(
    left: NativeLvRange,
    right: NativeLvRange,
) -> MappingResult<Option<NativeLvRange>> {
    let start = left.start.max(right.start);
    let end = left.end()?.min(right.end()?);
    if start >= end {
        return Ok(None);
    }
    Ok(Some(NativeLvRange::new(start, end - start)?))
}

pub(super) fn validate_traced_extent_map(
    extents: &[TracedLvExtent],
    requested: NativeLvRange,
) -> MappingResult<()> {
    let mut cursor = requested.start;
    for mapped in extents {
        if mapped.extent.logical_start != cursor || mapped.extent.length == 0 {
            return Err(LvmError::MetadataParseError {
                line: 0,
                message: "native LV mapping contains a gap, overlap or empty extent".into(),
            }
            .into());
        }
        cursor = checked_add(cursor, mapped.extent.length, "native LV mapping size")?;
    }
    if cursor != requested.end()? {
        return Err(LvmError::MetadataParseError {
            line: 0,
            message: "native LV mapping does not cover the complete requested range".into(),
        }
        .into());
    }
    Ok(())
}
