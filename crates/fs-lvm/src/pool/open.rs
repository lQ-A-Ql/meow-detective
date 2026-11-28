use super::{lv_info_from_meta, LvInfo, LvmPool, LvmPoolPlan};
use crate::error::{LvmError, Result};
use crate::metadata::{
    LvMeta, RaidComponent, SegmentArea, SegmentDependencies, SegmentType, VolumeGroup,
};
use crate::read_plan::{NativeLvPathStep, NativeLvReadPlanLimits, NativeLvReadSpan};
use crate::LvReader;
use std::{io, mem::size_of};

impl LvmPoolPlan {
    /// Shared allocation estimate using native container capacities, without serialization.
    pub fn metadata_memory_bound(&self) -> io::Result<u64> {
        let mut bytes = MetadataBytes(0);
        bytes.add::<Self>(1)?;
        bytes.add::<usize>(8)?;
        bytes.add::<VolumeGroup>(1)?;
        bytes.add::<Vec<(String, u64)>>(2)?;
        bytes.add::<Vec<String>>(1)?;
        bytes.string(&self.volume_group.name)?;
        bytes.string(&self.volume_group.id)?;
        bytes.add::<crate::metadata::PvMeta>(self.physical_volumes.capacity())?;
        for volume in &self.physical_volumes {
            bytes.string(&volume.name)?;
            bytes.string(&volume.uuid)?;
        }
        bytes.add::<LvMeta>(self.logical_volumes.capacity())?;
        for volume in &self.logical_volumes {
            bytes.string(&volume.name)?;
            bytes.string(&volume.uuid)?;
            bytes.strings(&volume.status)?;
            bytes.add::<crate::metadata::SegmentMeta>(volume.segments.capacity())?;
            for segment in &volume.segments {
                bytes.add::<(String, u64)>(segment.stripes.capacity())?;
                for (name, _) in &segment.stripes {
                    bytes.string(name)?;
                }
                bytes.add::<SegmentArea>(segment.areas.capacity())?;
                for area in &segment.areas {
                    match area {
                        SegmentArea::PhysicalVolume { name, .. }
                        | SegmentArea::LogicalVolume { name, .. } => bytes.string(name)?,
                        SegmentArea::Unassigned { .. } => {}
                    }
                }
                if let SegmentType::Unsupported { type_name } = &segment.seg_type {
                    bytes.string(type_name)?;
                }
                bytes.dependencies(&segment.dependencies)?;
            }
        }
        for offsets in [&self.pv_start_offsets, &self.pv_data_offsets] {
            bytes.add::<(String, u64)>(offsets.capacity())?;
            for (name, _) in offsets.iter() {
                bytes.string(name)?;
            }
        }
        bytes.strings(&self.warnings)?;
        Ok(bytes.0)
    }

    /// Metadata preparation plus bounded leaf/path vectors, including growth and conversion.
    pub(crate) fn read_plan_memory_bound(&self, limits: NativeLvReadPlanLimits) -> io::Result<u64> {
        limits
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let identifier = self
            .logical_volumes
            .iter()
            .map(|volume| volume.uuid.capacity())
            .chain(
                self.physical_volumes
                    .iter()
                    .map(|volume| volume.uuid.capacity()),
            )
            .max()
            .unwrap_or(0);
        let mut path = MetadataBytes(0);
        path.add::<NativeLvPathStep>(1)?;
        path.add::<u8>(identifier)?;
        path.scale(self.logical_volumes.len().clamp(1, 64))?;
        path.scale(2)?;
        path.add::<NativeLvReadSpan>(1)?;
        path.add::<crate::segment::TracedLvExtent>(1)?;
        path.add::<u8>(identifier)?;
        path.scale(limits.max_spans)?;
        // Prepared references/segments fit within four native metadata allocations;
        // four leaf vectors cover reallocations and extent-to-plan conversion.
        let mut bytes = MetadataBytes(self.metadata_memory_bound()?);
        bytes.add::<u8>(usize::try_from(path.0).map_err(|_| memory_overflow())?)?;
        bytes.scale(4)?;
        Ok(bytes.0)
    }
}

struct MetadataBytes(u64);

impl MetadataBytes {
    fn add<T>(&mut self, count: usize) -> io::Result<()> {
        let count = u64::try_from(count).map_err(|_| memory_overflow())?;
        let size = u64::try_from(size_of::<T>()).map_err(|_| memory_overflow())?;
        self.0 = count
            .checked_mul(size)
            .and_then(|bytes| self.0.checked_add(bytes))
            .ok_or_else(memory_overflow)?;
        Ok(())
    }

    fn scale(&mut self, count: usize) -> io::Result<()> {
        self.0 = self
            .0
            .checked_mul(u64::try_from(count).map_err(|_| memory_overflow())?)
            .ok_or_else(memory_overflow)?;
        Ok(())
    }

    fn string(&mut self, value: &String) -> io::Result<()> {
        self.add::<u8>(value.capacity())
    }

    fn strings(&mut self, values: &Vec<String>) -> io::Result<()> {
        self.add::<String>(values.capacity())?;
        for value in values {
            self.string(value)?;
        }
        Ok(())
    }

    fn dependencies(&mut self, dependencies: &SegmentDependencies) -> io::Result<()> {
        for value in [
            &dependencies.thin_pool,
            &dependencies.metadata,
            &dependencies.pool,
            &dependencies.data,
            &dependencies.origin,
            &dependencies.external_origin,
            &dependencies.cow_store,
            &dependencies.merging_store,
            &dependencies.cache_pool,
            &dependencies.metadata_id,
            &dependencies.data_id,
        ]
        .into_iter()
        .flatten()
        {
            self.string(value)?;
        }
        self.add::<RaidComponent>(dependencies.raid_components.capacity())?;
        for component in &dependencies.raid_components {
            self.string(&component.data_lv)?;
            if let Some(value) = &component.metadata_lv {
                self.string(value)?;
            }
        }
        Ok(())
    }
}

fn memory_overflow() -> io::Error {
    io::Error::new(
        io::ErrorKind::OutOfMemory,
        "native LVM metadata memory estimate overflows",
    )
}

impl LvmPool {
    pub fn metadata_plan(&self) -> super::LvmPoolPlan {
        self.metadata.clone()
    }

    pub fn volume_index(&self, vg_uuid: &str, lv_uuid: &str) -> Result<usize> {
        let normalize = |value: &str| value.replace('-', "").to_ascii_lowercase();
        if vg_uuid.is_empty()
            || lv_uuid.is_empty()
            || normalize(&self.volume_group.id) != normalize(vg_uuid)
        {
            return Err(LvmError::MetadataParseError {
                line: 0,
                message: "logical volume group UUID differs from the selected version".into(),
            });
        }
        self.logical_volumes
            .iter()
            .position(|volume| normalize(&volume.uuid) == normalize(lv_uuid))
            .ok_or_else(|| LvmError::MetadataParseError {
                line: 0,
                message: "logical volume UUID is absent from the selected version".into(),
            })
    }

    pub fn open_volume_by_uuid(
        &self,
        vg_uuid: &str,
        lv_uuid: &str,
    ) -> Result<Box<dyn evidence_core::EvidenceReader>> {
        self.open_volume_reader(self.volume_index(vg_uuid, lv_uuid)?)
    }

    pub fn list_volumes(&self) -> Vec<LvInfo> {
        self.logical_volumes.iter().map(lv_info_from_meta).collect()
    }

    pub fn list_direct_volumes(&self) -> Vec<(usize, LvInfo)> {
        self.logical_volumes
            .iter()
            .enumerate()
            .filter(|(_, logical_volume)| logical_volume.is_directly_mappable())
            .map(|(index, logical_volume)| (index, lv_info_from_meta(logical_volume)))
            .collect()
    }

    pub fn open_volume(&self, index: usize) -> Result<LvReader> {
        self.open_mapped_volume(index)
    }

    pub fn open_volume_with_limits(
        &self,
        index: usize,
        limits: NativeLvReadPlanLimits,
    ) -> Result<LvReader> {
        LvReader::from_pool(self, index, limits)
    }

    pub(crate) fn open_mapped_volume(&self, index: usize) -> Result<LvReader> {
        self.open_volume_with_limits(index, LvReader::READ_PLAN_LIMITS)
    }

    pub fn volume_group(&self) -> &VolumeGroup {
        &self.volume_group
    }

    pub fn physical_volume_data_offsets(&self) -> &[(String, u64)] {
        &self.pv_data_offsets
    }

    pub fn physical_volume_offsets(&self) -> &[(String, u64)] {
        &self.pv_start_offsets
    }

    /// Diagnostics recorded during discovery, e.g. additional volume groups
    /// present on the supplied readers that were not selected.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}
