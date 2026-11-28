//! Logical-to-physical extent mapping for LVM logical volumes.

mod area;
mod linear;
mod math;
mod range;
mod striped;

use std::collections::BTreeMap;

use crate::error::{LvmError, Result};
use crate::metadata::{LvMeta, LvRole, SegmentMeta, SegmentType, VolumeGroup};
use crate::read_plan::{
    MappingBudget, NativeLvPathStep, NativeLvRange, NativeLvReadPlanError, NativeLvReadPlanLimits,
};
use linear::build_linear;
pub use range::map_extent_window;
use range::{intersect_ranges, validate_traced_extent_map};
use striped::{build_striped, StripeGeometry};

type MappingResult<T> = std::result::Result<T, NativeLvReadPlanError>;

/// A resolved contiguous byte range on one physical volume.
#[derive(Debug, Clone)]
pub struct LvExtent {
    pub logical_start: u64,
    pub physical_offset: u64,
    pub length: u64,
    pub pv_index: usize,
}

pub(crate) struct TracedLvExtent {
    pub(crate) extent: LvExtent,
    pub(crate) path: Vec<NativeLvPathStep>,
    pub(crate) pv_uuid: String,
}

struct PreparedSegment<'a> {
    metadata: &'a SegmentMeta,
    range: NativeLvRange,
    stripe: Option<StripeGeometry>,
}

struct PreparedVolume<'a> {
    metadata: &'a LvMeta,
    segments: Vec<PreparedSegment<'a>>,
    size: u64,
    depth: usize,
}

struct MapContext<'a> {
    vg: &'a VolumeGroup,
    pv_data_offsets: &'a [(String, u64)],
    pv_data_sizes: Option<&'a [u64]>,
    extent_size_bytes: u64,
    volumes: BTreeMap<&'a str, PreparedVolume<'a>>,
    purpose: MappingPurpose,
}

#[derive(Clone, Copy)]
enum MappingPurpose {
    MetadataValidation,
    ReadPlan,
}

const MAX_LOGICAL_VOLUME_MAPPING_DEPTH: usize = 64;

/// Validate every direct LV and its dependencies under one VG-wide budget.
/// This checks complete metadata geometry and emits no extent or read span.
/// Native label data sizes use the same order as `pv_data_offsets`.
pub fn validate_direct_metadata(
    volume_group: &VolumeGroup,
    pv_data_offsets: &[(String, u64)],
    pv_data_sizes: &[u64],
    limits: NativeLvReadPlanLimits,
) -> Result<()> {
    if pv_data_sizes.len() != pv_data_offsets.len() {
        return Err(metadata_error(
            "native PV data-area sizes do not match the PV coordinates",
        ));
    }
    let mut budget = MappingBudget::new(limits).map_err(validation_error)?;
    let mut context = new_context(
        volume_group,
        pv_data_offsets,
        Some(pv_data_sizes),
        MappingPurpose::MetadataValidation,
    )
    .map_err(validation_error)?;
    for volume in &volume_group.logical_volumes {
        budget.visit().map_err(validation_error)?;
        let segment_count =
            u64::try_from(volume.segments.len()).map_err(|_| LvmError::MappingTraversalLimit)?;
        budget.charge(segment_count).map_err(validation_error)?;
        if volume.is_directly_mappable() {
            prepare_volume(&mut context, volume, &mut Vec::new(), true, &mut budget)
                .map_err(|error| reader_error(error, volume))?;
            let requested = NativeLvRange::new(0, volume.size_bytes).map_err(validation_error)?;
            validate_source_ranges(&context, &volume.name, requested, &mut budget)
                .map_err(|error| reader_error(error, volume))?;
        }
    }
    Ok(())
}

/// Build every native extent using the same range formulas as bounded plans.
pub fn build_extent_map(
    volume_group: &VolumeGroup,
    logical_volume: &LvMeta,
    pv_data_offsets: &[(String, u64)],
) -> Result<Vec<LvExtent>> {
    let mut budget = MappingBudget::complete_reader();
    let result = (|| {
        let context = prepare_context(
            volume_group,
            logical_volume,
            pv_data_offsets,
            false,
            MappingPurpose::MetadataValidation,
            &mut budget,
        )?;
        let size = context.volumes[logical_volume.name.as_str()].size;
        let requested = NativeLvRange::new(0, size)?;
        build_extent_map_inner(&context, &logical_volume.name, requested, &mut budget)
    })();
    result
        .map(|map| map.into_iter().map(|mapped| mapped.extent).collect())
        .map_err(|error| reader_error(error, logical_volume))
}

pub(crate) fn build_traced_extent_range(
    volume_group: &VolumeGroup,
    logical_volume: &LvMeta,
    pv_data_offsets: &[(String, u64)],
    requested: NativeLvRange,
    limits: NativeLvReadPlanLimits,
) -> MappingResult<Vec<TracedLvExtent>> {
    let mut budget = MappingBudget::new(limits)?;
    requested.validate(logical_volume.size_bytes)?;
    let context = prepare_context(
        volume_group,
        logical_volume,
        pv_data_offsets,
        true,
        MappingPurpose::ReadPlan,
        &mut budget,
    )?;
    build_extent_map_inner(&context, &logical_volume.name, requested, &mut budget)
}

fn prepare_context<'a>(
    vg: &'a VolumeGroup,
    volume: &'a LvMeta,
    pv_data_offsets: &'a [(String, u64)],
    verify_root_size: bool,
    purpose: MappingPurpose,
    budget: &mut MappingBudget,
) -> MappingResult<MapContext<'a>> {
    let mut context = new_context(vg, pv_data_offsets, None, purpose)?;
    prepare_volume(
        &mut context,
        volume,
        &mut Vec::new(),
        verify_root_size,
        budget,
    )?;
    Ok(context)
}

fn new_context<'a>(
    vg: &'a VolumeGroup,
    pv_data_offsets: &'a [(String, u64)],
    pv_data_sizes: Option<&'a [u64]>,
    purpose: MappingPurpose,
) -> MappingResult<MapContext<'a>> {
    let extent_size_bytes = math::checked_mul(vg.extent_size, 512, "VG extent byte size")?;
    if extent_size_bytes == 0 {
        return Err(metadata_error("VG extent size is zero").into());
    }
    Ok(MapContext {
        vg,
        pv_data_offsets,
        pv_data_sizes,
        extent_size_bytes,
        volumes: BTreeMap::new(),
        purpose,
    })
}

fn prepare_volume<'a>(
    context: &mut MapContext<'a>,
    volume: &'a LvMeta,
    path: &mut Vec<&'a str>,
    verify_size: bool,
    budget: &mut MappingBudget,
) -> MappingResult<usize> {
    budget.visit()?;
    if matches!(volume.role, LvRole::ThinVolume) {
        return Err(thin_mapping_error(context, volume, path));
    }
    if path.len() >= MAX_LOGICAL_VOLUME_MAPPING_DEPTH {
        return Err(depth_error().into());
    }
    if path.contains(&volume.name.as_str()) {
        return Err(metadata_error(&format!(
            "cyclic LVM logical-volume area reference: {} -> {}",
            path.join(" -> "),
            volume.name
        ))
        .into());
    }
    if let Some(prepared) = context.volumes.get(volume.name.as_str()) {
        if path.len() + prepared.depth > MAX_LOGICAL_VOLUME_MAPPING_DEPTH {
            return Err(depth_error().into());
        }
        return Ok(prepared.depth);
    }
    budget.metadata_entries(volume.segments.len())?;
    let mut metadata = volume.segments.iter().collect::<Vec<_>>();
    metadata.sort_by_key(|segment| segment.start_extent);
    if metadata.is_empty() {
        return Err(metadata_error("native LV metadata contains no segments").into());
    }
    path.push(&volume.name);
    let mut segments = Vec::with_capacity(metadata.len());
    let mut cursor = 0;
    let mut depth = 1;
    for segment in metadata {
        let prepared = prepare_segment(context, volume, segment, path)?;
        if prepared.range.start != cursor {
            return Err(metadata_error("native LV metadata contains a gap or overlap").into());
        }
        cursor = prepared.range.end()?;
        for (index, area) in segment.areas.iter().enumerate() {
            budget.visit()?;
            let length = match prepared.stripe {
                Some(stripe) => stripe.area_length(prepared.range.length, index)?,
                None => prepared.range.length,
            };
            let child_depth = area::validate_area_range(context, area, length, path, budget)?;
            depth = depth.max(child_depth + 1);
        }
        segments.push(prepared);
    }
    if verify_size && cursor != volume.size_bytes {
        return Err(metadata_error(&format!(
            "native LV metadata covers {cursor} bytes but LV size is {}",
            volume.size_bytes
        ))
        .into());
    }
    path.pop();
    context.volumes.insert(
        &volume.name,
        PreparedVolume {
            metadata: volume,
            segments,
            size: cursor,
            depth,
        },
    );
    Ok(depth)
}

fn prepare_segment<'a>(
    context: &MapContext<'_>,
    volume: &LvMeta,
    segment: &'a SegmentMeta,
    path: &[&str],
) -> MappingResult<PreparedSegment<'a>> {
    let stripe = match &segment.seg_type {
        SegmentType::Linear => {
            linear::validate_linear(segment)?;
            None
        }
        SegmentType::Striped {
            stripe_count,
            stripe_size,
        } => Some(StripeGeometry::new(segment, *stripe_count, *stripe_size)?),
        SegmentType::ThinVolume => return Err(thin_mapping_error(context, volume, path)),
        kind => return Err(unsupported_segment_error(volume, kind, path).into()),
    };
    let start = math::checked_mul(
        segment.start_extent,
        context.extent_size_bytes,
        "segment logical start",
    )?;
    let length = math::checked_mul(
        segment.extent_count,
        context.extent_size_bytes,
        "segment byte length",
    )?;
    if length == 0 {
        return Err(metadata_error("native LV metadata contains an empty segment").into());
    }
    Ok(PreparedSegment {
        metadata: segment,
        range: NativeLvRange::new(start, length)?,
        stripe,
    })
}

fn build_extent_map_inner(
    context: &MapContext<'_>,
    name: &str,
    requested: NativeLvRange,
    budget: &mut MappingBudget,
) -> MappingResult<Vec<TracedLvExtent>> {
    budget.visit()?;
    let volume = context
        .volumes
        .get(name)
        .ok_or_else(|| metadata_error("native LV was not validated before mapping"))?;
    requested.validate(volume.size)?;
    let end = requested.end()?;
    let first = volume
        .segments
        .partition_point(|segment| segment.range.start <= requested.start)
        .saturating_sub(1);
    let mut map = Vec::new();
    for segment in &volume.segments[first..] {
        if segment.range.start >= end || requested.length == 0 {
            break;
        }
        budget.visit()?;
        let Some(selected) = intersect_ranges(segment.range, requested)? else {
            continue;
        };
        let extents = match segment.stripe {
            Some(stripe) => build_striped(context, segment, stripe, selected, budget)?,
            None => build_linear(context, segment, selected, budget)?,
        };
        map.extend(extents);
    }
    for mapped in &mut map {
        budget.visit()?;
        mapped.path.insert(
            0,
            NativeLvPathStep {
                lv_uuid: volume.metadata.uuid.clone(),
                range: NativeLvRange::new(mapped.extent.logical_start, mapped.extent.length)?,
            },
        );
    }
    validate_traced_extent_map(&map, requested)?;
    Ok(map)
}

fn validate_source_ranges(
    context: &MapContext<'_>,
    name: &str,
    requested: NativeLvRange,
    budget: &mut MappingBudget,
) -> MappingResult<()> {
    budget.visit()?;
    let volume = context
        .volumes
        .get(name)
        .ok_or_else(|| metadata_error("source ranges require validated LV metadata"))?;
    requested.validate(volume.size)?;
    let end = requested.end()?;
    let first = volume
        .segments
        .partition_point(|segment| segment.range.start <= requested.start)
        .saturating_sub(1);
    for segment in &volume.segments[first..] {
        if segment.range.start >= end || requested.length == 0 {
            break;
        }
        budget.visit()?;
        let Some(selected) = intersect_ranges(segment.range, requested)? else {
            continue;
        };
        let relative = selected.start - segment.range.start;
        for (index, area) in segment.metadata.areas.iter().enumerate() {
            budget.visit()?;
            let (start, length) = match segment.stripe {
                Some(stripe) => {
                    let start = if relative == 0 {
                        0
                    } else {
                        stripe.area_length(relative, index)?
                    };
                    let end = stripe.area_length(
                        math::checked_add(relative, selected.length, "member logical end")?,
                        index,
                    )?;
                    (start, end - start)
                }
                None => (relative, selected.length),
            };
            if length != 0 {
                area::validate_area_sources(context, area, start, length, budget)?;
            }
        }
    }
    Ok(())
}

fn unsupported_segment_error(volume: &LvMeta, kind: &SegmentType, path: &[&str]) -> LvmError {
    let feature = match kind {
        SegmentType::Raid0 { .. } => "raid0 (requires LVM2 raid0_lvs/raids component LV mapping)",
        SegmentType::Raid1 { .. } | SegmentType::Raid10 { .. } => {
            "raid1/raid10 (requires LVM component LV graph mapping)"
        }
        SegmentType::Raid5 { .. } | SegmentType::Raid6 { .. } => {
            "raid5/raid6 (parity RAID requires reconstruction logic)"
        }
        SegmentType::ThinVolume => "thin",
        SegmentType::ThinPool => "thin-pool",
        SegmentType::Snapshot => "snapshot",
        SegmentType::CacheVolume => "cache",
        SegmentType::CachePool => "cache-pool",
        SegmentType::Unsupported { type_name } => type_name,
        SegmentType::Linear | SegmentType::Striped { .. } => "unexpected mapping segment",
    };
    LvmError::UnsupportedSegment {
        lv_name: volume.name.clone(),
        seg_type: format!("{feature} (dependency chain: {})", path.join(" -> ")),
    }
}

fn thin_mapping_error(
    context: &MapContext<'_>,
    volume: &LvMeta,
    path: &[&str],
) -> NativeLvReadPlanError {
    match context.purpose {
        MappingPurpose::ReadPlan => NativeLvReadPlanError::ThinMetadataRequired,
        MappingPurpose::MetadataValidation => {
            let mut chain = path.to_vec();
            if chain.last().copied() != Some(volume.name.as_str()) {
                chain.push(&volume.name);
            }
            unsupported_segment_error(volume, &SegmentType::ThinVolume, &chain).into()
        }
    }
}

fn metadata_error(message: &str) -> LvmError {
    LvmError::MetadataParseError {
        line: 0,
        message: message.into(),
    }
}

fn depth_error() -> LvmError {
    metadata_error(&format!(
        "logical-volume dependency chain exceeds maximum depth {MAX_LOGICAL_VOLUME_MAPPING_DEPTH}"
    ))
}

fn reader_error(error: NativeLvReadPlanError, volume: &LvMeta) -> LvmError {
    match error {
        NativeLvReadPlanError::ThinMetadataRequired => LvmError::UnsupportedSegment {
            lv_name: volume.name.clone(),
            seg_type: "thin (requires admitted thin metadata)".into(),
        },
        NativeLvReadPlanError::Unsupported { feature, .. } => LvmError::UnsupportedSegment {
            lv_name: volume.name.clone(),
            seg_type: feature,
        },
        error => validation_error(error),
    }
}

fn validation_error(error: NativeLvReadPlanError) -> LvmError {
    match error {
        NativeLvReadPlanError::Native(error) => error,
        NativeLvReadPlanError::TraversalLimit => LvmError::MappingTraversalLimit,
        NativeLvReadPlanError::SpanLimit => LvmError::MappingSpanLimit,
        error => metadata_error(&error.to_string()),
    }
}

#[cfg(test)]
#[path = "../tests/unit/segment.rs"]
mod tests;
