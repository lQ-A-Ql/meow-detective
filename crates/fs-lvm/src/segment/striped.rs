use crate::error::{LvmError, Result};
use crate::metadata::SegmentMeta;
use crate::read_plan::{MappingBudget, NativeLvRange};

use super::area::map_area_range;
use super::math::{checked_add, checked_mul};
use super::{MapContext, MappingResult, PreparedSegment, TracedLvExtent};

#[derive(Clone, Copy)]
pub(super) struct StripeGeometry {
    count: u64,
    size: u64,
}

struct StripeWindow {
    area_index: usize,
    area_offset: u64,
    length: u64,
}

impl StripeGeometry {
    pub(super) fn new(segment: &SegmentMeta, count: u64, size_sectors: u64) -> Result<Self> {
        validate_stripe_count(segment, count)?;
        let size = checked_mul(size_sectors, 512, "striped stripe_size byte length")?;
        if size == 0 {
            return Err(LvmError::MetadataParseError {
                line: 0,
                message: "striped segment has stripe_size 0".into(),
            });
        }
        Ok(Self { count, size })
    }

    fn window(self, segment_offset: u64, requested_length: u64) -> Result<StripeWindow> {
        let chunk_number = segment_offset / self.size;
        let area_index = usize::try_from(chunk_number % self.count).map_err(|_| {
            LvmError::MetadataParseError {
                line: 0,
                message: "stripe index exceeds the host index range".into(),
            }
        })?;
        let stripe_set = chunk_number / self.count;
        let in_chunk_offset = segment_offset % self.size;
        Ok(StripeWindow {
            area_index,
            area_offset: checked_add(
                checked_mul(stripe_set, self.size, "striped set byte offset")?,
                in_chunk_offset,
                "striped in-chunk offset",
            )?,
            length: (self.size - in_chunk_offset).min(requested_length),
        })
    }

    /// Last used byte for this member, computed without enumerating stripes.
    pub(super) fn area_length(self, segment_length: u64, index: usize) -> Result<u64> {
        let index = u64::try_from(index).map_err(|_| LvmError::MetadataParseError {
            line: 0,
            message: "stripe area index exceeds u64".into(),
        })?;
        let last_chunk = (segment_length - 1) / self.size;
        if index > last_chunk {
            return Ok(0);
        }
        let member_last_chunk = checked_add(
            index,
            checked_mul(
                (last_chunk - index) / self.count,
                self.count,
                "last stripe set",
            )?,
            "last member stripe",
        )?;
        let start = checked_mul(member_last_chunk, self.size, "last member stripe start")?;
        let selected = self.window(start, segment_length - start)?;
        checked_add(
            selected.area_offset,
            selected.length,
            "striped member byte length",
        )
    }
}

pub(super) fn build_striped(
    context: &MapContext<'_>,
    segment: &PreparedSegment<'_>,
    stripe: StripeGeometry,
    requested: NativeLvRange,
    budget: &mut MappingBudget,
) -> MappingResult<Vec<TracedLvExtent>> {
    let mut map = Vec::new();
    let mut cursor = requested.start;
    let end = requested.end()?;
    while cursor < end {
        budget.visit()?;
        let selected = stripe.window(cursor - segment.range.start, end - cursor)?;
        map.extend(map_area_range(
            context,
            &segment.metadata.areas[selected.area_index],
            cursor,
            selected.area_offset,
            selected.length,
            budget,
        )?);
        cursor = checked_add(cursor, selected.length, "striped logical cursor")?;
    }
    Ok(map)
}

fn validate_stripe_count(segment: &SegmentMeta, stripe_count: u64) -> Result<()> {
    if stripe_count == 0 {
        return Err(LvmError::MetadataParseError {
            line: 0,
            message: "striped segment has stripe_count 0".to_string(),
        });
    }
    let area_count = segment.areas.len();
    if area_count == 0 {
        return Err(LvmError::MetadataParseError {
            line: 0,
            message: "striped segment has no data areas".to_string(),
        });
    }
    let expected_count =
        usize::try_from(stripe_count).map_err(|_| LvmError::MetadataParseError {
            line: 0,
            message: "striped segment stripe_count exceeds the host index range".into(),
        })?;
    if area_count != expected_count {
        return Err(LvmError::MetadataParseError {
            line: 0,
            message: format!(
                "striped segment stripe_count {stripe_count} does not match {area_count} data area entries"
            ),
        });
    }
    Ok(())
}
