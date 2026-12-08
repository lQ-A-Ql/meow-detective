use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use evidence_core::EvidenceReader;

use crate::datasource_service::normalize_lvm_uuid_for_match;
use source_kernel::partition_probe::{LvmLogicalVolumeIdentity, LvmPhysicalVolumeSource};

pub struct LvmPoolRequestCache {
    pools: HashMap<LvmPoolCacheKey, fs_lvm::LvmPool>,
}

impl Default for LvmPoolRequestCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LvmPoolRequestCache {
    pub fn new() -> Self {
        Self {
            pools: HashMap::new(),
        }
    }

    pub fn open_volume_with_source_reader<F>(
        &mut self,
        source_path: &Path,
        identity: &LvmLogicalVolumeIdentity,
        open_reader: &mut F,
    ) -> std::io::Result<Box<dyn EvidenceReader>>
    where
        F: FnMut(
                &Path,
                Option<&LvmPhysicalVolumeSource>,
            ) -> std::io::Result<Box<dyn EvidenceReader>>
            + ?Sized,
    {
        let key = LvmPoolCacheKey::from_identity(source_path, identity);
        if !self.pools.contains_key(&key) {
            self.pools.insert(
                key.clone(),
                discover_lvm_pool_with_source_reader(source_path, identity, open_reader)?,
            );
        }
        open_lvm_volume_from_pool(
            self.pools
                .get(&key)
                .expect("pool was inserted before lookup"),
            identity,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LvmPoolCacheKey {
    source_path: PathBuf,
    vg_uuid: String,
    vg_name: String,
    pv_offsets: Vec<u64>,
    pv_sources: Vec<(String, u64, Option<String>, String)>,
}

impl LvmPoolCacheKey {
    fn from_identity(source_path: &Path, identity: &LvmLogicalVolumeIdentity) -> Self {
        Self {
            source_path: source_path.to_owned(),
            vg_uuid: identity.vg_uuid.clone(),
            vg_name: identity.vg_name.clone(),
            pv_offsets: identity.pv_offsets.clone(),
            pv_sources: identity
                .pv_sources
                .iter()
                .map(|source| {
                    (
                        source.source_path.clone(),
                        source.offset,
                        source.source_kind.as_ref().map(ToString::to_string),
                        normalize_lvm_uuid_for_match(&source.pv_uuid),
                    )
                })
                .collect(),
        }
    }
}

fn validate_identity(identity: &LvmLogicalVolumeIdentity) -> std::io::Result<()> {
    if identity.pv_offsets.is_empty() {
        return Err(invalid_input(
            "LVM preview identity has no physical volume offsets",
        ));
    }
    if !identity.pv_sources.is_empty() && identity.pv_sources.len() != identity.pv_offsets.len() {
        return Err(invalid_input(format!(
            "LVM preview identity has {} PV offsets but {} PV sources",
            identity.pv_offsets.len(),
            identity.pv_sources.len()
        )));
    }
    if identity
        .pv_sources
        .iter()
        .any(|source| source.source_kind.is_none())
    {
        return Err(invalid_input("LVM member has no source kind"));
    }
    Ok(())
}

fn discover_lvm_pool_with_source_reader<F>(
    source_path: &Path,
    identity: &LvmLogicalVolumeIdentity,
    open_reader: &mut F,
) -> std::io::Result<fs_lvm::LvmPool>
where
    F: FnMut(&Path, Option<&LvmPhysicalVolumeSource>) -> std::io::Result<Box<dyn EvidenceReader>>
        + ?Sized,
{
    validate_identity(identity)?;
    let mut readers = Vec::with_capacity(identity.pv_offsets.len());
    for (index, pv_offset) in identity.pv_offsets.iter().enumerate() {
        let source = identity.pv_sources.get(index);
        let reader_path = source
            .map(|source| Path::new(&source.source_path))
            .unwrap_or(source_path);
        let mut reader = open_reader(reader_path, source)?;
        if let Some(source) = source {
            validate_preview_lvm_pv_source(reader.as_mut(), *pv_offset, source)?;
        }
        readers.push(reader);
    }
    fs_lvm::LvmPool::discover(readers, identity.pv_offsets.clone()).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("LVM discovery failed for preview: {error}"),
        )
    })
}

fn validate_preview_lvm_pv_source(
    reader: &mut dyn EvidenceReader,
    expected_offset: u64,
    expected_source: &LvmPhysicalVolumeSource,
) -> std::io::Result<()> {
    if expected_source.pv_uuid.is_empty() {
        return Ok(());
    }
    let label = fs_lvm::label::parse_pv_label(reader, expected_offset).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "LVM preview PV '{}' at offset {} label validation failed: {}",
                crate::datasource_service::lvm_source_fingerprint(&expected_source.source_path),
                expected_offset,
                error
            ),
        )
    })?;
    if normalize_lvm_uuid_for_match(&label.pv_uuid)
        != normalize_lvm_uuid_for_match(&expected_source.pv_uuid)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "LVM preview PV '{}' at offset {} UUID mismatch: expected {}, found {}",
                crate::datasource_service::lvm_source_fingerprint(&expected_source.source_path),
                expected_offset,
                expected_source.pv_uuid,
                label.pv_uuid
            ),
        ));
    }
    Ok(())
}

fn open_lvm_volume_from_pool(
    pool: &fs_lvm::LvmPool,
    identity: &LvmLogicalVolumeIdentity,
) -> std::io::Result<Box<dyn EvidenceReader>> {
    if identity.vg_uuid.is_empty()
        || normalize_lvm_uuid_for_match(&pool.volume_group().id)
            != normalize_lvm_uuid_for_match(&identity.vg_uuid)
    {
        return Err(invalid_input(
            "LVM preview volume group UUID does not match the published identity",
        ));
    }
    let index = find_volume_index(pool, identity).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!(
                "LVM logical volume not found for preview: {}/{}",
                identity.vg_name, identity.lv_name
            ),
        )
    })?;
    pool.open_volume_reader(index).map_err(|error| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("LVM logical volume open failed for preview: {error}"),
        )
    })
}

fn find_volume_index(pool: &fs_lvm::LvmPool, identity: &LvmLogicalVolumeIdentity) -> Option<usize> {
    let volumes = pool.list_volumes();
    volumes.iter().position(|volume| {
        !identity.lv_uuid.is_empty()
            && normalize_lvm_uuid_for_match(&volume.uuid)
                == normalize_lvm_uuid_for_match(&identity.lv_uuid)
    })
}

fn invalid_input(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into())
}
