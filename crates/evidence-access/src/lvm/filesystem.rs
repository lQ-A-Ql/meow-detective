use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use evidence_core::FileSystemReader;

use crate::datasource_service::{
    self, ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemProbe,
};
use crate::file_service::{
    filesystem_locators::preview_candidate_for_locator, open_block_filesystem, FileServiceError,
};

use super::plan::LvmPlanError;

pub struct PreparedLvmFilesystem {
    pool: Arc<super::mapping_cache::SharedLvmPool>,
    index: usize,
    descriptor: std::path::PathBuf,
}

impl PreparedLvmFilesystem {
    pub fn open(descriptor_path: &Path, cancel: &AtomicBool) -> Result<Self, LvmPlanError> {
        let plan = super::descriptor::read_lvm_descriptor(descriptor_path)?;
        let (pool, index) = super::reader::validated_pool(&plan, cancel)?;
        Ok(Self {
            pool,
            index,
            descriptor: descriptor_path.canonicalize()?,
        })
    }

    pub fn probe(&self) -> Result<ImageFilesystemProbe, LvmPlanError> {
        let mut reader = self.pool.open_volume(self.index)?;
        probe_reader(&mut reader)
    }

    pub fn filesystem(
        &self,
        candidate: &ImageFilesystemCandidate,
    ) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
        let reader = self.pool.open_volume(self.index)?;
        let preview = preview_candidate_for_locator(candidate)?;
        open_block_filesystem(&preview.filesystem_kind, reader, preview.offset)
    }

    pub fn preview_filesystem(
        &self,
        candidate: &crate::file_service::PreviewPartitionCandidate,
    ) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
        let reader = self.pool.open_volume(self.index)?;
        open_block_filesystem(&candidate.filesystem_kind, reader, candidate.offset)
    }

    pub fn validate_descriptor(&self, path: &Path) -> Result<(), FileServiceError> {
        if path.canonicalize()? != self.descriptor {
            return Err(FileServiceError::security(
                "prepared LVM reader belongs to another descriptor",
            ));
        }
        Ok(())
    }
}

pub fn probe_lvm_filesystems(
    descriptor_path: &Path,
    cancel: &AtomicBool,
) -> Result<ImageFilesystemProbe, LvmPlanError> {
    PreparedLvmFilesystem::open(descriptor_path, cancel)?.probe()
}

fn probe_reader<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
) -> Result<ImageFilesystemProbe, LvmPlanError> {
    let mut probe = datasource_service::detect_image_filesystem(reader)?;
    if probe
        .candidates
        .iter()
        .any(|candidate| candidate.kind == ImageFilesystemKind::LvmPool)
    {
        return Err(LvmPlanError::InvalidContentIdentity);
    }
    let indices = datasource_service::assign_effective_partition_indices(&probe.candidates);
    for (position, candidate) in probe.candidates.iter_mut().enumerate() {
        candidate.partition_index = Some(datasource_service::effective_partition_index(
            candidate, position, &indices,
        ));
    }
    Ok(probe)
}

pub fn open_lvm_filesystem(
    descriptor_path: &Path,
    candidate: &ImageFilesystemCandidate,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    let cancel = AtomicBool::new(false);
    PreparedLvmFilesystem::open(descriptor_path, &cancel)
        .map_err(|error| FileServiceError::other(error.to_string()))?
        .filesystem(candidate)
}

pub fn open_lvm_partition(
    source_id: &str,
    descriptor_path: &Path,
    partition_index: Option<usize>,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    super::persisted_inputs::validate(&domain::DataSourceId(source_id.to_owned()), descriptor_path)
        .map_err(|error| FileServiceError::other(error.to_string()))?;
    crate::file_service::registered_partition::open_registered_partition(
        source_id,
        descriptor_path,
        partition_index,
    )
}
