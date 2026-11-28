use std::sync::Arc;

use crate::{
    metadata::{LvMeta, VolumeGroup},
    pool_thin::{select_thin_volume, ThinVolumeSelection},
    read_plan::{
        native_error, plan_mapped_volume_read_budget, MappingBudget, NativeLvPathStep,
        NativeLvRange, NativeLvReadPlan, NativeLvReadPlanError, NativeLvReadPlanLimits,
        NativeLvReadSpan, NativeLvReadTarget, NativeThinMetadataDemand, NativeThinReadContinuation,
        NativeThinReadWitness, NativeZeroReason,
    },
    thin::{
        mapping::{map_window, validate_device},
        plan_reader::{plan_error, ThinPlanReader, ThinPlanState},
    },
    LvmPool,
};

pub(crate) fn metadata_demand(
    group: &VolumeGroup,
    index: usize,
    pv_data_offsets: &[(String, u64)],
    requested: NativeLvRange,
    budget: &mut MappingBudget,
) -> Result<NativeThinMetadataDemand, NativeLvReadPlanError> {
    let selected = selection(&group.logical_volumes, index, requested, budget)?;
    let metadata_view = plan_mapped_volume_read_budget(
        group,
        selected.metadata,
        pv_data_offsets,
        NativeLvRange::new(0, selected.metadata.size_bytes)?,
        budget,
    )?;
    Ok(NativeThinMetadataDemand {
        continuation: NativeThinReadContinuation {
            vg_uuid: group.id.clone(),
            vg_seqno: group.seqno,
            lv_uuid: selected.volume.uuid.clone(),
            volume_index: index,
            requested,
        },
        pool_lv_uuid: selected.pool.uuid.clone(),
        data_lv_uuid: selected.data.uuid.clone(),
        device_id: selected.device_id,
        expected_transaction_id: selected.transaction_id,
        metadata_view,
    })
}

pub(crate) fn plan_volume_read(
    pool: &LvmPool,
    index: usize,
    requested: NativeLvRange,
    limits: NativeLvReadPlanLimits,
) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
    let state = ThinPlanState::new(limits)?;
    plan_with_state(pool, index, requested, state)
}

pub(crate) fn continue_volume_read(
    pool: &LvmPool,
    demand: &NativeThinMetadataDemand,
    limits: NativeLvReadPlanLimits,
) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
    let continuation = &demand.continuation;
    if continuation.vg_uuid != pool.volume_group.id
        || continuation.vg_seqno != pool.volume_group.seqno
    {
        return Err(NativeLvReadPlanError::ThinContinuationChanged);
    }
    let state = ThinPlanState::new(limits)?;
    let expected = state.with_budget(|budget| {
        metadata_demand(
            &pool.volume_group,
            continuation.volume_index,
            &pool.pv_data_offsets,
            continuation.requested,
            budget,
        )
    })?;
    if expected != *demand {
        return Err(NativeLvReadPlanError::ThinContinuationChanged);
    }
    plan_with_state(
        pool,
        continuation.volume_index,
        continuation.requested,
        state,
    )
}

fn plan_with_state(
    pool: &LvmPool,
    index: usize,
    requested: NativeLvRange,
    state: Arc<ThinPlanState>,
) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
    let selected =
        state.with_budget(|budget| selection(&pool.logical_volumes, index, requested, budget))?;
    let reader = pool
        .open_mapped_volume(selected.metadata_index)
        .map_err(plan_error)?;
    let metadata = selected
        .open_metadata(Box::new(ThinPlanReader::new(
            Box::new(reader),
            state.clone(),
        )))
        .map_err(plan_error)?;
    validate_device(&metadata, selected.volume.size_bytes, selected.device_id)
        .map_err(plan_error)?;
    let mut spans = Vec::new();
    let mut position = requested.start;
    while position < requested.end()? {
        state.with_budget(MappingBudget::visit)?;
        let window = map_window(
            &metadata,
            selected.device_id,
            selected.volume.size_bytes,
            selected.data.size_bytes,
            position,
            requested.end()? - position,
        )
        .map_err(plan_error)?;
        let logical = NativeLvRange::new(position, window.length)?;
        match window.data_offset {
            Some(offset) => append_data(pool, &selected, offset, logical, &state, &mut spans)?,
            None => append_hole(&selected, logical, &state, &mut spans)?,
        }
        position = logical.end()?;
    }
    let detail = metadata
        .device_detail(selected.device_id)
        .map_err(plan_error)?
        .ok_or_else(|| crate::LvmError::MetadataParseError {
            line: 0,
            message: "validated thin device detail disappeared".into(),
        })?;
    let metadata_spans = metadata_spans(pool, &selected, &state)?;
    let superblock = metadata.superblock();
    Ok(NativeLvReadPlan {
        vg_uuid: pool.volume_group.id.clone(),
        vg_seqno: pool.volume_group.seqno,
        lv_uuid: selected.volume.uuid.clone(),
        requested,
        spans,
        thin_witness: Some(NativeThinReadWitness {
            pool_lv_uuid: selected.pool.uuid.clone(),
            metadata_lv_uuid: selected.metadata.uuid.clone(),
            data_lv_uuid: selected.data.uuid.clone(),
            transaction_id: superblock.transaction_id,
            device_id: selected.device_id,
            data_block_size: metadata.data_block_size_bytes().map_err(plan_error)?,
            mapping_root: superblock.mapping_root,
            details_root: superblock.details_root,
            metadata_snapshot: superblock.metadata_snapshot,
            device_transaction_id: detail.transaction_id,
            mapped_blocks: detail.mapped_blocks,
            metadata_spans,
        }),
    })
}

fn selection<'a>(
    volumes: &'a [LvMeta],
    index: usize,
    requested: NativeLvRange,
    budget: &mut MappingBudget,
) -> Result<ThinVolumeSelection<'a>, NativeLvReadPlanError> {
    let volume = volumes
        .get(index)
        .ok_or(crate::LvmError::LvIndexOutOfRange {
            index,
            count: volumes.len(),
        })?;
    requested.validate(volume.size_bytes)?;
    for volume in volumes {
        budget.charge(3)?;
        budget.charge(
            u64::try_from(volume.segments.len())
                .map_err(|_| NativeLvReadPlanError::TraversalLimit)?,
        )?;
    }
    select_thin_volume(volumes, index).map_err(|error| native_error(error, &volume.uuid))
}

fn append_data(
    pool: &LvmPool,
    selected: &ThinVolumeSelection<'_>,
    data_offset: u64,
    logical: NativeLvRange,
    state: &Arc<ThinPlanState>,
    output: &mut Vec<NativeLvReadSpan>,
) -> Result<(), NativeLvReadPlanError> {
    let plan = state.with_budget(|budget| {
        plan_mapped_volume_read_budget(
            &pool.volume_group,
            selected.data,
            &pool.pv_data_offsets,
            NativeLvRange::new(data_offset, logical.length)?,
            budget,
        )
    })?;
    for mut span in plan.spans {
        state.with_budget(|budget| {
            budget.charge(
                u64::try_from(span.lv_path.len())
                    .map_err(|_| NativeLvReadPlanError::TraversalLimit)?,
            )
        })?;
        let relative = span
            .logical_range
            .start
            .checked_sub(data_offset)
            .ok_or(NativeLvReadPlanError::RangeOverflow)?;
        span.logical_range = NativeLvRange::new(
            logical
                .start
                .checked_add(relative)
                .ok_or(NativeLvReadPlanError::RangeOverflow)?,
            span.logical_range.length,
        )?;
        span.lv_path.insert(
            0,
            NativeLvPathStep {
                lv_uuid: selected.volume.uuid.clone(),
                range: span.logical_range,
            },
        );
        output.push(span);
    }
    Ok(())
}

fn append_hole(
    selected: &ThinVolumeSelection<'_>,
    logical: NativeLvRange,
    state: &Arc<ThinPlanState>,
    output: &mut Vec<NativeLvReadSpan>,
) -> Result<(), NativeLvReadPlanError> {
    state.with_budget(MappingBudget::emit)?;
    output.push(NativeLvReadSpan {
        logical_range: logical,
        lv_path: vec![NativeLvPathStep {
            lv_uuid: selected.volume.uuid.clone(),
            range: logical,
        }],
        target: NativeLvReadTarget::Zero {
            reason: NativeZeroReason::UnmappedThinBlock,
        },
    });
    Ok(())
}

fn metadata_spans(
    pool: &LvmPool,
    selected: &ThinVolumeSelection<'_>,
    state: &Arc<ThinPlanState>,
) -> Result<Vec<NativeLvReadSpan>, NativeLvReadPlanError> {
    let mut spans = Vec::new();
    for range in state.ranges()? {
        let plan = state.with_budget(|budget| {
            plan_mapped_volume_read_budget(
                &pool.volume_group,
                selected.metadata,
                &pool.pv_data_offsets,
                range,
                budget,
            )
        })?;
        spans.extend(plan.spans);
    }
    Ok(spans)
}
