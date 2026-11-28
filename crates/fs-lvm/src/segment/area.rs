use crate::error::LvmError;
use crate::metadata::{LvMeta, SegmentArea};
use crate::read_plan::{MappingBudget, NativeLvRange, NativeLvReadPlanError};

use super::math::{checked_add, checked_mul};
use super::{
    build_extent_map_inner, metadata_error, prepare_volume, validate_source_ranges, LvExtent,
    MapContext, MappingResult, TracedLvExtent,
};

pub(super) fn map_area_range(
    context: &MapContext<'_>,
    area: &SegmentArea,
    logical_start: u64,
    area_relative_offset: u64,
    length: u64,
    budget: &mut MappingBudget,
) -> MappingResult<Vec<TracedLvExtent>> {
    budget.visit()?;
    match area {
        SegmentArea::PhysicalVolume { name, start_extent } => {
            budget.emit()?;
            let (extent, pv_uuid) = physical_extent(
                context,
                name,
                *start_extent,
                NativeLvRange::new(logical_start, length)?,
                area_relative_offset,
                true,
                budget,
            )?;
            Ok(vec![TracedLvExtent {
                extent,
                path: Vec::new(),
                pv_uuid,
            }])
        }
        SegmentArea::LogicalVolume { name, start_extent } => {
            let source = area_range(context, *start_extent, area_relative_offset, length)?;
            let mut mapped = build_extent_map_inner(context, name, source, budget)?;
            for item in &mut mapped {
                budget.visit()?;
                item.extent.logical_start = checked_add(
                    logical_start,
                    item.extent.logical_start - source.start,
                    "outer LV logical position",
                )?;
            }
            Ok(mapped)
        }
        SegmentArea::Unassigned { .. } => {
            Err(metadata_error("unassigned area was not validated before mapping").into())
        }
    }
}

pub(super) fn validate_area_range<'a>(
    context: &mut MapContext<'a>,
    area: &'a SegmentArea,
    length: u64,
    path: &mut Vec<&'a str>,
    budget: &mut MappingBudget,
) -> MappingResult<usize> {
    match area {
        SegmentArea::PhysicalVolume { name, start_extent } => {
            physical_extent(
                context,
                name,
                *start_extent,
                NativeLvRange::new(0, length)?,
                0,
                false,
                budget,
            )?;
            Ok(0)
        }
        SegmentArea::LogicalVolume { name, start_extent } => {
            let target = find_volume(context, name, budget)?;
            let depth = prepare_volume(context, target, path, true, budget)?;
            let range = area_range(context, *start_extent, 0, length)?;
            range.validate(target.size_bytes)?;
            Ok(depth)
        }
        SegmentArea::Unassigned { .. } => Err(LvmError::UnsupportedSegment {
            lv_name: path.last().copied().unwrap_or("<unknown>").into(),
            seg_type: "unassigned segment area".into(),
        }
        .into()),
    }
}

pub(super) fn validate_area_sources(
    context: &MapContext<'_>,
    area: &SegmentArea,
    relative: u64,
    length: u64,
    budget: &mut MappingBudget,
) -> MappingResult<()> {
    budget.visit()?;
    match area {
        SegmentArea::PhysicalVolume { name, start_extent } => {
            physical_extent(
                context,
                name,
                *start_extent,
                NativeLvRange::new(0, length)?,
                relative,
                true,
                budget,
            )?;
            Ok(())
        }
        SegmentArea::LogicalVolume { name, start_extent } => {
            let requested = area_range(context, *start_extent, relative, length)?;
            validate_source_ranges(context, name, requested, budget)
        }
        SegmentArea::Unassigned { .. } => {
            Err(metadata_error("unassigned source area was not validated").into())
        }
    }
}

fn area_range(
    context: &MapContext<'_>,
    start_extent: u64,
    relative: u64,
    length: u64,
) -> MappingResult<NativeLvRange> {
    let start = checked_add(
        checked_mul(start_extent, context.extent_size_bytes, "area byte start")?,
        relative,
        "area relative byte start",
    )?;
    NativeLvRange::new(start, length)
}

fn physical_extent(
    context: &MapContext<'_>,
    name: &str,
    start_extent: u64,
    logical: NativeLvRange,
    relative: u64,
    check_label: bool,
    budget: &mut MappingBudget,
) -> MappingResult<(LvExtent, String)> {
    let mut pv_index = None;
    for (index, (candidate, _)) in context.pv_data_offsets.iter().enumerate() {
        budget.visit()?;
        if candidate == name {
            pv_index = Some(index);
            break;
        }
    }
    let pv_index = pv_index.ok_or_else(|| LvmError::UnknownPhysicalVolume { name: name.into() })?;
    let mut metadata = None;
    for pv in &context.vg.physical_volumes {
        budget.visit()?;
        if pv.name == name {
            metadata = Some(pv);
            break;
        }
    }
    let pv = metadata.ok_or_else(|| LvmError::UnknownPhysicalVolume { name: name.into() })?;
    let selected = area_range(context, start_extent, relative, logical.length)?;
    let capacity = checked_mul(pv.pe_count, context.extent_size_bytes, "PV data capacity")?;
    selected.validate(capacity)?;
    if let Some(data_sizes) = context.pv_data_sizes.filter(|_| check_label) {
        let data_size = data_sizes
            .get(pv_index)
            .ok_or_else(|| metadata_error("native PV data-area size is missing"))?;
        selected.validate(*data_size)?;
    }
    let data_start = context.pv_data_offsets[pv_index].1;
    let physical_offset = checked_add(data_start, selected.start, "PV physical byte start")?;
    checked_add(physical_offset, logical.length, "PV physical byte end")?;
    Ok((
        LvExtent {
            logical_start: logical.start,
            physical_offset,
            length: logical.length,
            pv_index,
        },
        pv.uuid.clone(),
    ))
}

fn find_volume<'a>(
    context: &MapContext<'a>,
    name: &str,
    budget: &mut MappingBudget,
) -> MappingResult<&'a LvMeta> {
    for volume in &context.vg.logical_volumes {
        budget.visit()?;
        if volume.name == name {
            return Ok(volume);
        }
    }
    Err(NativeLvReadPlanError::Native(metadata_error(&format!(
        "unknown logical volume '{name}' referenced in segment mapping"
    ))))
}
