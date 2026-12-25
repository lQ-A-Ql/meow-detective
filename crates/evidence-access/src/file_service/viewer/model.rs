use persistence_source::{SourceReadAccess, SourceReadView};
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use source_kernel::partition_probe::{ImageFilesystemKind, LvmLogicalVolumeIdentity};

pub(crate) const FILE_HANDLE_PREFIX: &str = "file:";

pub enum RangeContentReader {
    Seekable(Box<dyn evidence_core::ReadSeek>),
    Streaming(Box<dyn Read>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewDescriptor {
    pub case_id: String,
    pub file_id: String,
    pub source_kind: String,
    pub source_path: String,
    pub partition_index: Option<usize>,
    pub filesystem_kind: Option<String>,
    pub path: String,
    pub mime: Option<String>,
    pub size: u64,
    pub data_source_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partition_candidates: Vec<PreviewPartitionCandidate>,
    #[serde(default)]
    pub entry_size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_modified_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceph_fs: Option<PreviewCephFsDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewCephFsDescriptor {
    pub filesystem_identity: String,
    pub filesystem_id: i64,
    pub fsmap_epoch: u32,
    pub inode: u64,
    pub stripe_unit: u32,
    pub stripe_count: u32,
    pub object_size: u32,
    pub pool_id: i64,
    pub pool_namespace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_data: Option<Vec<u8>>,
    pub projection_sha256: String,
    pub schema_version: u32,
    pub decoder_profile: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sparse_extents: Vec<ceph_reconstruction::ceph_reconstruction::CephFsSparseExtentProof>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewPartitionCandidate {
    pub partition_index: usize,
    pub filesystem_kind: ImageFilesystemKind,
    pub offset: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lvm_identity: Option<LvmLogicalVolumeIdentity>,
}

pub trait PreviewReadContext {
    fn wrap_content_reader(
        &mut self,
        reader: Box<dyn Read>,
    ) -> Result<Box<dyn Read>, crate::file_service::FileServiceError> {
        Ok(reader)
    }
    fn validate_read_scope(&mut self) -> Result<(), crate::file_service::FileServiceError> {
        Ok(())
    }
    fn conn(&self) -> SourceReadView<'_>;

    fn case_id(&self) -> &str {
        ""
    }

    fn get_cached_preview_descriptor(&mut self, _key: &str) -> Option<serde_json::Value> {
        None
    }

    fn set_cached_preview_descriptor(&mut self, _key: &str, _value: &serde_json::Value) {}

    fn open_evidence_reader(
        &mut self,
        descriptor: &PreviewDescriptor,
    ) -> Result<Box<dyn evidence_core::EvidenceReader>, crate::file_service::FileServiceError> {
        open_host_evidence_reader(
            &descriptor.source_kind,
            Path::new(&descriptor.source_path),
            &descriptor.case_id,
        )
    }

    fn open_candidate_block_reader(
        &mut self,
        descriptor: &PreviewDescriptor,
        candidate: &PreviewPartitionCandidate,
    ) -> Result<
        (
            Box<dyn evidence_core::EvidenceReader>,
            u64,
            ImageFilesystemKind,
        ),
        crate::file_service::FileServiceError,
    > {
        let source_path = Path::new(&descriptor.source_path);
        let mut lvm_cache = crate::lvm::LvmPoolRequestCache::new();
        let mut open_reader =
            |path: &Path,
             member: Option<&source_kernel::partition_probe::LvmPhysicalVolumeSource>| {
                if path != source_path
                    || member.is_some_and(|member| {
                        member
                            .source_kind
                            .as_ref()
                            .is_none_or(|kind| kind.to_string() != descriptor.source_kind)
                    })
                {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "context cannot open an independently registered LVM member",
                    ));
                }
                self.open_evidence_reader(descriptor)
                    .map_err(|error| std::io::Error::other(error.to_string()))
            };
        let (reader, filesystem_offset) =
            crate::file_service::open_candidate_block_reader_with_lvm_cache(
                source_path,
                candidate,
                &mut open_reader,
                &mut lvm_cache,
            )
            .map_err(crate::file_service::FileServiceError::Io)?;
        Ok((reader, filesystem_offset, candidate.filesystem_kind))
    }

    fn is_bitlocker_candidate(
        &self,
        _candidate: &PreviewPartitionCandidate,
    ) -> Result<bool, crate::file_service::FileServiceError> {
        Ok(false)
    }

    fn read_cephfs_range(
        &mut self,
        _descriptor: &PreviewDescriptor,
        _offset: u64,
        _length: usize,
    ) -> Result<Option<Vec<u8>>, crate::file_service::FileServiceError> {
        Ok(None)
    }

    fn take_xfs_scratch_allowance(&mut self) -> Option<crate::file_service::XfsScratchAllowance> {
        None
    }
}

impl<T: SourceReadAccess + ?Sized> PreviewReadContext for &T {
    fn conn(&self) -> SourceReadView<'_> {
        (*self).read()
    }
}

impl<T> PreviewReadContext for &mut T
where
    T: PreviewReadContext + ?Sized,
{
    fn wrap_content_reader(
        &mut self,
        reader: Box<dyn Read>,
    ) -> Result<Box<dyn Read>, crate::file_service::FileServiceError> {
        (**self).wrap_content_reader(reader)
    }
    fn validate_read_scope(&mut self) -> Result<(), crate::file_service::FileServiceError> {
        (**self).validate_read_scope()
    }
    fn conn(&self) -> SourceReadView<'_> {
        (**self).conn()
    }

    fn case_id(&self) -> &str {
        (**self).case_id()
    }

    fn get_cached_preview_descriptor(&mut self, key: &str) -> Option<serde_json::Value> {
        (**self).get_cached_preview_descriptor(key)
    }

    fn set_cached_preview_descriptor(&mut self, key: &str, value: &serde_json::Value) {
        (**self).set_cached_preview_descriptor(key, value);
    }

    fn open_evidence_reader(
        &mut self,
        descriptor: &PreviewDescriptor,
    ) -> Result<Box<dyn evidence_core::EvidenceReader>, crate::file_service::FileServiceError> {
        (**self).open_evidence_reader(descriptor)
    }

    fn open_candidate_block_reader(
        &mut self,
        descriptor: &PreviewDescriptor,
        candidate: &PreviewPartitionCandidate,
    ) -> Result<
        (
            Box<dyn evidence_core::EvidenceReader>,
            u64,
            ImageFilesystemKind,
        ),
        crate::file_service::FileServiceError,
    > {
        (**self).open_candidate_block_reader(descriptor, candidate)
    }

    fn is_bitlocker_candidate(
        &self,
        candidate: &PreviewPartitionCandidate,
    ) -> Result<bool, crate::file_service::FileServiceError> {
        (**self).is_bitlocker_candidate(candidate)
    }

    fn read_cephfs_range(
        &mut self,
        descriptor: &PreviewDescriptor,
        offset: u64,
        length: usize,
    ) -> Result<Option<Vec<u8>>, crate::file_service::FileServiceError> {
        (**self).read_cephfs_range(descriptor, offset, length)
    }

    fn take_xfs_scratch_allowance(&mut self) -> Option<crate::file_service::XfsScratchAllowance> {
        (**self).take_xfs_scratch_allowance()
    }
}

impl<'a, C: SourceReadAccess + ?Sized, G, S> PreviewReadContext for (&'a C, &'a str, G, S)
where
    G: FnMut(&str) -> Option<serde_json::Value>,
    S: FnMut(&str, &serde_json::Value),
{
    fn conn(&self) -> SourceReadView<'_> {
        self.0.read()
    }

    fn case_id(&self) -> &str {
        self.1
    }

    fn get_cached_preview_descriptor(&mut self, key: &str) -> Option<serde_json::Value> {
        (self.2)(key)
    }

    fn set_cached_preview_descriptor(&mut self, key: &str, value: &serde_json::Value) {
        (self.3)(key, value);
    }
}

pub fn open_host_evidence_reader(
    source_kind: &str,
    source_path: &Path,
    case_id: &str,
) -> Result<Box<dyn evidence_core::EvidenceReader>, crate::file_service::FileServiceError> {
    let kind = match source_kind {
        "e01" => domain::DataSourceKind::E01,
        "raw" => domain::DataSourceKind::Raw,
        "local_disk" => domain::DataSourceKind::LocalDisk,
        "android_sparse" => domain::DataSourceKind::AndroidSparse,
        "md_raid" => domain::DataSourceKind::MdRaid,
        "lvm_logical_volume" => domain::DataSourceKind::LvmLogicalVolume,
        other => {
            return Err(crate::file_service::FileServiceError::Unsupported(format!(
                "Evidence reader is not available for source kind '{other}'",
            )))
        }
    };
    crate::source_runtime::factory::open_reader_for_case(source_path, &kind, case_id)
        .map_err(crate::file_service::FileServiceError::Io)
}
