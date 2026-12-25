use super::*;
use crate::file_service::viewer::{
    descriptor_image_path_candidates, preview_partition_candidate_from_record, RangeContentReader,
};

impl SourceReadContext<'_> {
    pub fn with_prepared_lvm(mut self, filesystem: Arc<crate::lvm::PreparedLvmFilesystem>) -> Self {
        self.state.prepared_lvm = Some(filesystem);
        self
    }

    pub(super) fn prepared_lvm_header(
        &mut self,
        descriptor: &PreviewDescriptor,
        maximum: usize,
    ) -> Result<Option<Vec<u8>>, FileServiceError> {
        let Some(filesystem) = self.state.prepared_lvm.clone() else {
            return Ok(None);
        };
        if descriptor.source_kind != "lvm_logical_volume" {
            return Err(FileServiceError::security(
                "prepared LVM reader has another source kind",
            ));
        }
        filesystem.validate_descriptor(Path::new(&descriptor.source_path))?;
        let candidate = self.prepared_partition(descriptor)?;
        let key = format!("prepared-lvm:{}", candidate.partition_index);
        if !self.state.native_filesystems.contains_key(&key) {
            let xfs_scratch = self.state.xfs_scratch.take();
            self.state.native_filesystems.insert(
                key.clone(),
                filesystem.preview_filesystem_with_scratch(&candidate, xfs_scratch)?,
            );
        }
        let filesystem = self
            .state
            .native_filesystems
            .get(&key)
            .expect("prepared filesystem inserted");
        let length = maximum.min(descriptor.size as usize);
        for path in descriptor_image_path_candidates(descriptor) {
            match filesystem.read_file_range(&path, 0, length) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::NotFound
                            | std::io::ErrorKind::NotADirectory
                            | std::io::ErrorKind::IsADirectory
                    ) =>
                {
                    continue
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(FileServiceError::not_found(
            "prepared LVM file path was not found",
        ))
    }

    pub(super) fn prepared_lvm_range(
        &mut self,
        descriptor: &PreviewDescriptor,
    ) -> Result<Option<RangeContentReader>, FileServiceError> {
        let Some(prepared) = self.state.prepared_lvm.clone() else {
            return Ok(None);
        };
        prepared.validate_descriptor(Path::new(&descriptor.source_path))?;
        let candidate = self.prepared_partition(descriptor)?;
        let filesystem =
            prepared.preview_filesystem_with_scratch(&candidate, self.state.xfs_scratch.take())?;
        for path in descriptor_image_path_candidates(descriptor) {
            match filesystem.read_file_range(&path, 0, 0) {
                Ok(_) => {
                    return crate::file_service::open_filesystem_range_file(
                        filesystem,
                        path,
                        descriptor.size,
                    )
                    .map(RangeContentReader::Seekable)
                    .map(Some)
                    .map_err(Into::into)
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            }
        }
        Err(FileServiceError::not_found(
            "prepared LVM stream path was not found",
        ))
    }

    fn prepared_partition(
        &mut self,
        descriptor: &PreviewDescriptor,
    ) -> Result<crate::file_service::viewer::PreviewPartitionCandidate, FileServiceError> {
        if descriptor.data_source_id != self.data_source_id.0 {
            return Err(FileServiceError::security(
                "prepared file belongs to another source",
            ));
        }
        if self.state.prepared_lvm_partitions.is_none() {
            let partitions =
                crate::partition_query_service::PartitionQueryRepo::new(&self.source_conn)
                    .find_by_data_source(&self.data_source_id.0)?;
            self.state.prepared_lvm_partitions = Some(
                partitions
                    .iter()
                    .filter(|partition| partition.filesystem.is_some())
                    .map(preview_partition_candidate_from_record)
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        let candidates = self
            .state
            .prepared_lvm_partitions
            .as_ref()
            .expect("prepared LVM partitions initialized")
            .iter()
            .filter(|partition| {
                descriptor
                    .partition_index
                    .is_none_or(|index| partition.partition_index == index)
            })
            .collect::<Vec<_>>();
        let [partition] = candidates.as_slice() else {
            return Err(FileServiceError::invalid_input(
                "prepared LVM file requires one published partition",
            ));
        };
        Ok((*partition).clone())
    }
}
