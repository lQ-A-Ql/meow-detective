use std::sync::{Arc, Weak};

use evidence_access::storage_pools::{
    LvmPool, LvmPoolPlan, NativeLvRange, NativeLvReadPlanLimits, NativeLvReadTarget,
};
use evidence_core::EvidenceReader;
use evidence_emulation::CowDisk;

use crate::{emulation_bypass::EmulationBypassError, emulation_cow_reader::CowDiskReader};

/// Fixed native interpretation whose physical coordinates belong to one COW.
pub(crate) struct LvmCowMapping {
    metadata: LvmPoolPlan,
    volume_index: usize,
    vg_uuid: String,
    vg_seqno: u64,
    lv_uuid: String,
    pv_offsets: Vec<u64>,
    disk: Option<Weak<CowDisk>>,
}

impl LvmCowMapping {
    pub(crate) fn new(
        pool: &LvmPool,
        volume_index: usize,
        disk: Option<&Arc<CowDisk>>,
    ) -> Result<Self, EmulationBypassError> {
        let volumes = pool.list_volumes();
        let volume = volumes.get(volume_index).ok_or_else(|| {
            EmulationBypassError::Unsupported("selected COW logical volume is absent".into())
        })?;
        Ok(Self {
            metadata: pool.metadata_plan(),
            volume_index,
            vg_uuid: pool.volume_group().id.clone(),
            vg_seqno: pool.volume_group().seqno,
            lv_uuid: volume.uuid.clone(),
            pv_offsets: pool
                .physical_volume_offsets()
                .iter()
                .map(|(_, start)| *start)
                .collect(),
            disk: disk.map(Arc::downgrade),
        })
    }

    pub(crate) fn translate_run(
        &self,
        disk: &Arc<CowDisk>,
        offset: u64,
        requested: usize,
    ) -> Result<(u64, u64), EmulationBypassError> {
        let owner = self.disk.as_ref().and_then(Weak::upgrade).ok_or_else(|| {
            EmulationBypassError::Unsupported("LV writes require their owning COW session".into())
        })?;
        if !Arc::ptr_eq(&owner, disk) || disk.is_poisoned() {
            return Err(EmulationBypassError::Unsupported(
                "LV mapping COW scope changed".into(),
            ));
        }
        let requested = u64::try_from(requested)
            .map_err(|_| EmulationBypassError::Edit("LV write length exceeds u64".into()))?;
        if requested == 0 {
            return Err(EmulationBypassError::Edit("LV write range is empty".into()));
        }
        let length = requested.min(1024 * 1024 - offset % 512);
        let range = NativeLvRange::new(offset, length)
            .map_err(|error| EmulationBypassError::Edit(error.to_string()))?;
        let limits = NativeLvReadPlanLimits {
            max_visits: NativeLvReadPlanLimits::STANDARD.max_visits,
            max_spans: 2048,
        };
        let expected = self
            .metadata
            .plan_volume_read_with_limits(self.volume_index, range, limits)
            .map_err(|error| EmulationBypassError::Unsupported(error.to_string()))?;
        let readers = self
            .pv_offsets
            .iter()
            .map(|_| Box::new(CowDiskReader::new(disk.clone())) as Box<dyn EvidenceReader>)
            .collect();
        let current = LvmPool::discover(readers, self.pv_offsets.clone())
            .map_err(|error| EmulationBypassError::Unsupported(error.to_string()))?;
        let index = current
            .volume_index(&self.vg_uuid, &self.lv_uuid)
            .map_err(|error| EmulationBypassError::Unsupported(error.to_string()))?;
        if current.volume_group().seqno != self.vg_seqno {
            return Err(EmulationBypassError::Unsupported(
                "LV native version changed in COW".into(),
            ));
        }
        let actual = current
            .plan_volume_read_with_limits(index, range, limits)
            .map_err(|error| EmulationBypassError::Unsupported(error.to_string()))?;
        if actual != expected {
            return Err(EmulationBypassError::Unsupported(
                "LV write mapping changed in COW".into(),
            ));
        }
        for span in &actual.spans {
            let NativeLvReadTarget::PhysicalVolume { source_range, .. } = &span.target else {
                return Err(EmulationBypassError::Unsupported(
                    "COW writes require a physical LV data range".into(),
                ));
            };
            source_range
                .validate(disk.len())
                .map_err(|error| EmulationBypassError::Edit(error.to_string()))?;
        }
        let first = actual.spans.first().ok_or_else(|| {
            EmulationBypassError::Edit("LV write range has no physical mapping".into())
        })?;
        let NativeLvReadTarget::PhysicalVolume { source_range, .. } = &first.target else {
            return Err(EmulationBypassError::Unsupported(
                "LV write target has no physical bytes".into(),
            ));
        };
        if first.logical_range.start != offset || source_range.length == 0 {
            return Err(EmulationBypassError::Edit(
                "LV write range is not completely mapped".into(),
            ));
        }
        Ok((source_range.start, source_range.length))
    }
}

#[cfg(test)]
#[path = "../tests/unit/lvm_mapping_native.rs"]
mod tests;
