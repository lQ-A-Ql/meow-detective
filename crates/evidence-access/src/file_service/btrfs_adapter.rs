use super::{FileServiceError, PreviewDescriptor, RangeContentReader};
use domain::{structure::SourceRevisionRef, CaseId, DataSourceId, FileEntryId};
use std::path::Path;

pub(crate) fn open_evidence_file(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
    file_id: &FileEntryId,
    selected: Option<std::sync::Arc<domain::structure::ReadOperationPlan>>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Box<dyn evidence_core::EvidenceReader>, FileServiceError> {
    let source_id = DataSourceId(source.source_id.clone());
    let case_id = CaseId(source.case_id.clone());
    let ready = source_kernel::source_db::open_ready_source_read_only_by_id(
        conn, root, &case_id, &source_id,
    )
    .map_err(|error| error.into_db_error())?;
    let descriptor =
        super::viewer::preview_descriptor_for_case(&ready.connection, &case_id.0, file_id)?;
    if descriptor.data_source_id != source.source_id || descriptor.source_kind != "btrfs_pool" {
        return Err(FileServiceError::security(
            "Btrfs file target belongs to another source",
        ));
    }
    let path = descriptor
        .path
        .strip_prefix("[P0]/")
        .unwrap_or(&descriptor.path);
    if let Some(selected) = selected {
        let scope =
            source_kernel::source_runtime::read_scope::SourceReadScope::acquire(root, source)?;
        let (filesystem, observations) =
            crate::btrfs_pool::open_observed_filesystem(conn, source, &scope, cancel)
                .map_err(|error| FileServiceError::Io(std::io::Error::other(error)))?;
        let reader =
            crate::btrfs_pool::open_file_in_filesystem(&filesystem, path, descriptor.size)?;
        return Ok(Box::new(
            source_kernel::source_runtime::native_proof::NativeProofReader::new(
                reader,
                scope,
                selected,
                observations,
            )?,
        ));
    }
    crate::btrfs_pool::open_file(conn, root, source, path, descriptor.size)
        .map_err(|error| FileServiceError::Io(std::io::Error::other(error)))
}

pub(super) fn open_descriptor(
    descriptor: &PreviewDescriptor,
) -> Result<RangeContentReader, FileServiceError> {
    let path = Path::new(&descriptor.source_path);
    let root = path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(|| FileServiceError::security("Btrfs descriptor has no case workspace"))?;
    let case = persistence_sqlite::CaseReadSession::open(&root.join("app.db"))?;
    let repo = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&case);
    let source_id = DataSourceId(descriptor.data_source_id.clone());
    if Path::new(&repo.source_path(&source_id)?) != path {
        return Err(FileServiceError::security(
            "Btrfs descriptor differs from its registered source",
        ));
    }
    let (reference, _) =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
            .current(&descriptor.case_id, &descriptor.data_source_id)?;
    Ok(RangeContentReader::Seekable(Box::new(open_evidence_file(
        &case,
        root,
        &reference,
        &FileEntryId(descriptor.file_id.clone()),
        None,
        &std::sync::atomic::AtomicBool::new(false),
    )?)))
}
