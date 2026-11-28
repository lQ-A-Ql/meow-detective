use crate::{
    metadata::{LvMeta, VolumeGroup},
    segment::build_traced_extent_range,
    LvmError, LvmPool, LvmPoolPlan,
};

use super::{
    native_error, NativeLvRange, NativeLvReadPlan, NativeLvReadPlanError, NativeLvReadPlanLimits,
    NativeLvReadSpan, NativeLvReadTarget,
};

impl LvmPoolPlan {
    /// Resolve a range using this immutable metadata plan's PV coordinates.
    pub fn plan_volume_read(
        &self,
        index: usize,
        requested: NativeLvRange,
    ) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
        self.plan_volume_read_with_limits(index, requested, NativeLvReadPlanLimits::STANDARD)
    }

    pub fn plan_volume_read_with_limits(
        &self,
        index: usize,
        requested: NativeLvRange,
        limits: NativeLvReadPlanLimits,
    ) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
        let volume = self
            .logical_volumes
            .get(index)
            .ok_or(LvmError::LvIndexOutOfRange {
                index,
                count: self.logical_volumes.len(),
            })?;
        plan_mapped_volume_read_with_limits(
            &self.volume_group,
            volume,
            &self.pv_data_offsets,
            requested,
            limits,
        )
    }
}
impl LvmPool {
    /// Resolve a range using this pool's PV reader order and absolute coordinates.
    pub fn plan_volume_read(
        &self,
        index: usize,
        requested: NativeLvRange,
    ) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
        self.plan_volume_read_with_limits(index, requested, NativeLvReadPlanLimits::STANDARD)
    }

    pub fn plan_volume_read_with_limits(
        &self,
        index: usize,
        requested: NativeLvRange,
        limits: NativeLvReadPlanLimits,
    ) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
        let volume = self
            .logical_volumes
            .get(index)
            .ok_or(LvmError::LvIndexOutOfRange {
                index,
                count: self.logical_volumes.len(),
            })?;
        plan_mapped_volume_read_with_limits(
            &self.volume_group,
            volume,
            &self.pv_data_offsets,
            requested,
            limits,
        )
    }
}

/// Resolve requested bytes without enumerating unrequested stripe chunks.
/// PV offsets are absolute coordinates in the pool's reader order.
pub fn plan_mapped_volume_read(
    volume_group: &VolumeGroup,
    volume: &LvMeta,
    pv_data_offsets: &[(String, u64)],
    requested: NativeLvRange,
) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
    plan_mapped_volume_read_with_limits(
        volume_group,
        volume,
        pv_data_offsets,
        requested,
        NativeLvReadPlanLimits::STANDARD,
    )
}

pub fn plan_mapped_volume_read_with_limits(
    volume_group: &VolumeGroup,
    volume: &LvMeta,
    pv_data_offsets: &[(String, u64)],
    requested: NativeLvRange,
    limits: NativeLvReadPlanLimits,
) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
    let extents =
        build_traced_extent_range(volume_group, volume, pv_data_offsets, requested, limits)
            .map_err(|error| match error {
                NativeLvReadPlanError::Native(error) => native_error(error, &volume.uuid),
                error => error,
            })?;
    let spans = extents
        .into_iter()
        .map(|mapped| {
            let extent = mapped.extent;
            Ok(NativeLvReadSpan {
                logical_range: NativeLvRange::new(extent.logical_start, extent.length)?,
                lv_path: mapped.path,
                target: NativeLvReadTarget::PhysicalVolume {
                    pv_index: extent.pv_index,
                    pv_uuid: mapped.pv_uuid,
                    source_range: NativeLvRange::new(extent.physical_offset, extent.length)?,
                },
            })
        })
        .collect::<Result<Vec<_>, NativeLvReadPlanError>>()?;
    Ok(NativeLvReadPlan {
        vg_uuid: volume_group.id.clone(),
        vg_seqno: volume_group.seqno,
        lv_uuid: volume.uuid.clone(),
        requested,
        spans,
        thin_witness: None,
    })
}
