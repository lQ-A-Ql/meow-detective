use std::{io::Read, path::Path};

use domain::FileEntry;
use evidence_core::EvidenceReader;
use persistence_source::SourceReadAccess;

use crate::file_service::{
    open_block_filesystem, open_candidate_block_reader,
    viewer::{
        entry_image_path_candidates, open_e01_reader_cached, open_first_image_path,
        partition::{is_previewable_partition_status, preview_partition_candidate_from_record},
    },
    FileServiceError,
};
use crate::partition_query_service::PartitionQueryRepo;

pub(crate) fn open_e01_file(
    conn: &(impl SourceReadAccess + ?Sized),
    source_path: &str,
    entry: &FileEntry,
    expected_partition_index: Option<usize>,
) -> Result<Box<dyn Read>, FileServiceError> {
    open_e01_file_with_reader_factory(conn, source_path, entry, expected_partition_index, |path| {
        open_e01_reader_cached(path, "").map(|reader| Box::new(reader) as Box<dyn EvidenceReader>)
    })
}

pub(crate) fn open_e01_file_with_reader_factory<F>(
    conn: &(impl SourceReadAccess + ?Sized),
    source_path: &str,
    entry: &FileEntry,
    expected_partition_index: Option<usize>,
    mut open_reader: F,
) -> Result<Box<dyn Read>, FileServiceError>
where
    F: FnMut(&Path) -> std::io::Result<Box<dyn EvidenceReader>>,
{
    let partitions = PartitionQueryRepo::new(conn).find_by_data_source(&entry.data_source_id.0)?;
    let expected = expected_partition_index.ok_or_else(|| {
        FileServiceError::invalid_input("Image file access requires an exact partition index")
    })?;
    let partition = partitions
        .iter()
        .find(|partition| partition.partition_index as usize == expected)
        .ok_or_else(|| FileServiceError::not_found("Published partition was not found"))?;
    if !is_previewable_partition_status(&partition.status) {
        return Err(FileServiceError::Unsupported(
            "Published partition is not readable".into(),
        ));
    }
    let candidate = preview_partition_candidate_from_record(partition)?;
    let mut open_member =
        |path: &Path, member: Option<&source_kernel::partition_probe::LvmPhysicalVolumeSource>| {
            crate::file_service::viewer::io::open_declared_source_reader(
                path,
                member,
                "e01",
                &mut open_reader,
            )
        };
    let (reader, offset) =
        open_candidate_block_reader(Path::new(source_path), &candidate, &mut open_member)?;
    let filesystem =
        open_block_filesystem(candidate.filesystem_kind, reader, offset, candidate.length)?;
    open_first_image_path(filesystem.as_ref(), &entry_image_path_candidates(entry))
        .map_err(FileServiceError::Io)
}
