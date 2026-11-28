use crate::error::{LvmError, Result};
use crate::read_plan::NativeLvRange;

use super::{math::checked_add, LvExtent, MappingResult, TracedLvExtent};

pub fn map_extent_window(
    extents: &[LvExtent],
    logical_start: u64,
    requested_length: u64,
) -> Result<LvExtent> {
    checked_add(
        logical_start,
        requested_length,
        "requested logical range end",
    )?;
    let index = extents
        .partition_point(|extent| extent.logical_start <= logical_start)
        .checked_sub(1)
        .ok_or_else(|| missing_range(logical_start))?;
    let extent = &extents[index];
    let end = checked_add(extent.logical_start, extent.length, "logical extent end")?;
    if logical_start >= end {
        return Err(missing_range(logical_start));
    }
    let length = requested_length.min(end - logical_start);
    let physical_offset = checked_add(
        extent.physical_offset,
        logical_start - extent.logical_start,
        "sliced physical extent start",
    )?;
    checked_add(physical_offset, length, "sliced physical extent end")?;
    Ok(LvExtent {
        logical_start,
        physical_offset,
        length,
        pv_index: extent.pv_index,
    })
}

fn missing_range(position: u64) -> LvmError {
    LvmError::MetadataParseError {
        line: 0,
        message: format!("logical range at byte {position} has no proven extent mapping"),
    }
}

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
