use std::io::Read;

use super::{archive, logical};
use crate::file_service::{
    viewer::{
        open_descriptor_image_file_with_context, open_lvm_volume_file_seekable,
        open_mdraid_file_seekable, PreviewDescriptor, PreviewReadContext, RangeContentReader,
    },
    FileServiceError,
};

pub(crate) fn open_file_content_for_descriptor_with_context<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
) -> Result<Box<dyn Read>, FileServiceError>
where
    C: PreviewReadContext,
{
    Ok(
        match open_range_content_for_descriptor_with_context(context, descriptor)? {
            RangeContentReader::Seekable(reader) => reader as Box<dyn Read>,
            RangeContentReader::Streaming(reader) => reader,
        },
    )
}

pub(crate) fn open_range_content_for_descriptor_with_context<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
) -> Result<RangeContentReader, FileServiceError>
where
    C: PreviewReadContext,
{
    match descriptor.source_kind.as_str() {
        "e01" | "raw" | "local_disk" | "android_sparse" | "ceph_rbd" | "nested_range" => {
            open_descriptor_image_file_with_context(context, descriptor)
        }
        "logical_directory" => {
            logical::open_descriptor_seekable(descriptor).map(RangeContentReader::Seekable)
        }
        "logical_archive" => {
            archive::open_descriptor_seekable(descriptor).map(RangeContentReader::Seekable)
        }
        "md_raid" => open_mdraid_descriptor_file(descriptor),
        "lvm_logical_volume" => open_lvm_volume_descriptor_file(descriptor),
        "btrfs_pool" => crate::file_service::btrfs_adapter::open_descriptor(descriptor),
        other => unsupported_source(other),
    }
}

fn unsupported_source<T>(kind: &str) -> Result<T, FileServiceError> {
    Err(FileServiceError::other(format!(
        "Range reading is not yet wired for data source kind '{kind}'"
    )))
}

fn open_mdraid_descriptor_file(
    descriptor: &PreviewDescriptor,
) -> Result<RangeContentReader, FileServiceError> {
    let entry = crate::file_service::viewer::descriptor_file_entry(descriptor);
    open_mdraid_file_seekable(
        &descriptor.data_source_id,
        &descriptor.source_path,
        &entry,
        descriptor.partition_index,
    )
    .map(RangeContentReader::Seekable)
}

fn open_lvm_volume_descriptor_file(
    descriptor: &PreviewDescriptor,
) -> Result<RangeContentReader, FileServiceError> {
    let entry = crate::file_service::viewer::descriptor_file_entry(descriptor);
    open_lvm_volume_file_seekable(
        &descriptor.data_source_id,
        &descriptor.source_path,
        &entry,
        descriptor.partition_index,
    )
    .map(RangeContentReader::Seekable)
}
