use std::path::Path;

use domain::{evidence_lineage::GenerationRef, file_catalog::FileEntryRow};
use domain::{CaseId, DataSourceId, FileEntry, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::CaseReadAccess;

use super::shared::{
    catalog_scope, open_source_for_data_source, open_source_for_file_id,
    resolve_catalog_file_reference,
};
use crate::file_service::FileServiceError;
use persistence_source::control::GlobalFileId;

pub fn get_file_metadata_for_ref(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &domain::evidence_lineage::EvidenceRef,
) -> Result<FileEntryRow, FileServiceError> {
    let (global, scope) = resolve_catalog_file_reference(case_conn, case_root, case_id, file_ref)?;
    let generation = scope.generation_ref()?;
    let conn = open_source_for_data_source(case_conn, case_root, case_id, &global.data_source_id)?;
    let entry = FileRepo::new(&conn)
        .find_by_id(&global.local_id)?
        .ok_or_else(|| FileServiceError::not_found("File entry does not exist"))?;
    let mut row = scoped_row(&entry, &global.data_source_id, &generation)?;
    super::digests::apply_file_sha256(
        case_conn,
        case_root,
        case_id,
        &global.data_source_id,
        std::slice::from_mut(&mut row),
    )?;
    scope.validate_cached()?;
    Ok(row)
}

pub fn get_file_metadata_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<FileEntryRow, FileServiceError> {
    let global = GlobalFileId::parse(&FileEntryId(file_id.to_owned()))?;
    let scope = catalog_scope(case_conn, case_root, case_id, &global.data_source_id)?;
    let generation = scope.generation_ref()?;
    let (_, conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    let entry = FileRepo::new(&conn)
        .find_by_id(&global.local_id)?
        .ok_or_else(|| FileServiceError::not_found("File entry does not exist"))?;
    let mut row = scoped_row(&entry, &global.data_source_id, &generation)?;
    super::digests::apply_file_sha256(
        case_conn,
        case_root,
        case_id,
        &global.data_source_id,
        std::slice::from_mut(&mut row),
    )?;
    scope.validate_cached()?;
    Ok(row)
}

pub(super) fn scoped_row(
    entry: &FileEntry,
    source_id: &DataSourceId,
    generation: &GenerationRef,
) -> Result<FileEntryRow, FileServiceError> {
    if entry.data_source_id != *source_id {
        return Err(FileServiceError::security(
            "File entry source does not match",
        ));
    }
    let mut row = super::super::lookup::file_entry_to_row(entry, generation)?;
    row.id = GlobalFileId::new(source_id.clone(), entry.id.clone())
        .encode()
        .0;
    row.parent_id = row.parent_id.map(|id| {
        GlobalFileId::new(source_id.clone(), FileEntryId(id))
            .encode()
            .0
    });
    Ok(row)
}
