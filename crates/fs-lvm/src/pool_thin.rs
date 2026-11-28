use evidence_core::EvidenceReader;

use crate::error::{LvmError, Result};
use crate::metadata::{LvMeta, LvRole, SegmentDependencies};
use crate::thin::ThinMetadata;
use crate::{lv_info_from_meta, LvInfo, LvmPool, ThinLvReader};

impl LvmPool {
    /// List volumes that can be opened as read-only block devices.
    ///
    /// This includes directly mapped linear/striped LVs and visible dm-thin
    /// volumes whose pool dependencies can be resolved at open time.
    pub fn list_readable_volumes(&self) -> Vec<(usize, LvInfo)> {
        self.logical_volumes
            .iter()
            .enumerate()
            .filter(|(_, lv)| lv.is_directly_mappable() || self.is_supported_thin_volume(lv))
            .map(|(index, lv)| (index, lv_info_from_meta(lv)))
            .collect()
    }

    /// Open a logical volume as a boxed evidence reader.
    ///
    /// Unlike [`Self::open_volume`], this can return alternate reader
    /// implementations such as dm-thin virtual volumes. Thin snapshots that
    /// reference an `origin`/`external_origin` are rejected with
    /// [`LvmError::UnsupportedThinSnapshotOrigin`]; the reader resolves
    /// unmapped blocks as zeroes and cannot fall back to an origin volume.
    pub fn open_volume_reader(&self, index: usize) -> Result<Box<dyn EvidenceReader>> {
        if index >= self.logical_volumes.len() {
            return Err(LvmError::LvIndexOutOfRange {
                index,
                count: self.logical_volumes.len(),
            });
        }
        let lv = &self.logical_volumes[index];
        if matches!(lv.role, LvRole::ThinVolume) {
            return Ok(Box::new(self.open_thin_volume(index)?));
        }
        Ok(Box::new(self.open_mapped_volume(index)?))
    }

    fn open_thin_volume(&self, index: usize) -> Result<ThinLvReader> {
        let selected = select_thin_volume(&self.logical_volumes, index)?;
        let metadata_reader: Box<dyn EvidenceReader> =
            Box::new(self.open_mapped_volume(selected.metadata_index)?);
        let thin_metadata = selected.open_metadata(metadata_reader)?;
        let data_reader: Box<dyn EvidenceReader> =
            Box::new(self.open_mapped_volume(selected.data_index)?);
        ThinLvReader::new(
            thin_metadata,
            data_reader,
            selected.volume.name.clone(),
            selected.volume.size_bytes,
            selected.device_id,
        )
    }

    fn is_supported_thin_volume(&self, lv: &LvMeta) -> bool {
        if !lv.is_visible() || !matches!(lv.role, LvRole::ThinVolume) {
            return false;
        }
        self.logical_volumes
            .iter()
            .position(|candidate| std::ptr::eq(candidate, lv))
            .is_some_and(|index| select_thin_volume(&self.logical_volumes, index).is_ok())
    }
}

pub(crate) struct ThinVolumeSelection<'a> {
    pub(crate) volume: &'a LvMeta,
    pub(crate) pool: &'a LvMeta,
    pub(crate) metadata: &'a LvMeta,
    pub(crate) data: &'a LvMeta,
    pub(crate) metadata_index: usize,
    pub(crate) data_index: usize,
    pub(crate) device_id: u64,
    pub(crate) transaction_id: u64,
    chunk_size: Option<u64>,
}

impl ThinVolumeSelection<'_> {
    pub(crate) fn open_metadata(&self, reader: Box<dyn EvidenceReader>) -> Result<ThinMetadata> {
        let metadata = ThinMetadata::open_for_pool(reader, self.transaction_id)?;
        if self
            .chunk_size
            .is_some_and(|size| size != u64::from(metadata.superblock().data_block_size_sectors))
        {
            return Err(metadata_error(format!(
                "thin pool '{}' chunk size differs from its metadata block size",
                self.pool.name
            )));
        }
        Ok(metadata)
    }
}

pub(crate) fn select_thin_volume(
    volumes: &[LvMeta],
    index: usize,
) -> Result<ThinVolumeSelection<'_>> {
    let volume = volumes.get(index).ok_or(LvmError::LvIndexOutOfRange {
        index,
        count: volumes.len(),
    })?;
    let dependencies = thin_volume_dependencies(volume)?;
    if let Some((origin_kind, origin)) = thin_snapshot_origin(dependencies) {
        return Err(LvmError::UnsupportedThinSnapshotOrigin {
            lv_name: volume.name.clone(),
            origin_kind,
            origin: origin.to_owned(),
        });
    }
    let pool_name = dependencies.thin_pool.as_deref().ok_or_else(|| {
        metadata_error(format!(
            "thin volume '{}' has no pool dependency",
            volume.name
        ))
    })?;
    let (_, pool) = find_dependency(volumes, pool_name)?;
    let pool_dependencies = thin_pool_dependencies(pool)?;
    let metadata_name = pool_dependencies
        .metadata
        .as_deref()
        .ok_or_else(|| metadata_error("thin pool metadata dependency is missing".into()))?;
    let data_name = pool_dependencies
        .pool
        .as_deref()
        .ok_or_else(|| metadata_error("thin pool data dependency is missing".into()))?;
    let (metadata_index, metadata) = find_dependency(volumes, metadata_name)?;
    let (data_index, data) = find_dependency(volumes, data_name)?;
    if metadata_index == data_index || metadata.uuid == data.uuid {
        return Err(metadata_error(
            "thin metadata and data dependencies coincide".into(),
        ));
    }
    Ok(ThinVolumeSelection {
        volume,
        pool,
        metadata,
        data,
        metadata_index,
        data_index,
        device_id: dependencies
            .device_id
            .ok_or_else(|| metadata_error("thin device ID is missing".into()))?,
        transaction_id: pool_dependencies
            .transaction_id
            .ok_or(LvmError::MissingThinPoolTransaction)?,
        chunk_size: pool_dependencies.chunk_size,
    })
}

fn find_dependency<'a>(volumes: &'a [LvMeta], name: &str) -> Result<(usize, &'a LvMeta)> {
    let mut matching = volumes
        .iter()
        .enumerate()
        .filter(|(_, volume)| volume.name == name);
    let selected = matching
        .next()
        .ok_or_else(|| metadata_error(format!("thin dependency '{name}' was not found")))?;
    if matching.next().is_some() {
        return Err(metadata_error(format!(
            "thin dependency '{name}' is ambiguous"
        )));
    }
    Ok(selected)
}

fn thin_snapshot_origin(dependencies: &SegmentDependencies) -> Option<(&'static str, &str)> {
    if let Some(origin) = dependencies.external_origin.as_deref() {
        return Some(("external_origin", origin));
    }
    dependencies
        .origin
        .as_deref()
        .map(|origin| ("origin", origin))
}

fn thin_volume_dependencies(lv: &LvMeta) -> Result<&SegmentDependencies> {
    if !matches!(lv.role, LvRole::ThinVolume)
        || lv.segments.len() != 1
        || lv.segments[0].start_extent != 0
    {
        return Err(metadata_error(format!(
            "logical volume '{}' is not a thin volume",
            lv.name
        )));
    }
    lv.segments
        .iter()
        .find(|segment| {
            segment.dependencies.thin_pool.is_some() && segment.dependencies.device_id.is_some()
        })
        .map(|segment| &segment.dependencies)
        .ok_or_else(|| metadata_error(format!("logical volume '{}' is not a thin volume", lv.name)))
}

fn thin_pool_dependencies(lv: &LvMeta) -> Result<&SegmentDependencies> {
    if !matches!(lv.role, LvRole::ThinPool)
        || lv.segments.len() != 1
        || lv.segments[0].start_extent != 0
    {
        return Err(metadata_error(format!(
            "logical volume '{}' is not a thin pool",
            lv.name
        )));
    }
    lv.segments
        .iter()
        .find(|segment| {
            segment.dependencies.metadata.is_some() && segment.dependencies.pool.is_some()
        })
        .map(|segment| &segment.dependencies)
        .ok_or_else(|| metadata_error(format!("logical volume '{}' is not a thin pool", lv.name)))
}

fn metadata_error(message: String) -> LvmError {
    LvmError::MetadataParseError { line: 0, message }
}
