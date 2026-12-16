use std::path::Path;

use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef},
    CaseId, DataSourceId, DataSourceKind,
};
use persistence_sqlite::{repositories::DataSourceRepo, CaseReadAccess};
use source_kernel::source_runtime::{require_generation, SourceReadScope};

use super::{get_file_path_for_entry, FileServiceError, SourceReadContext};

/// Bind the actual host file behind a catalog reference before the scope is shared.
/// The supplied scope remains pinned to the reference's original catalog generation.
pub fn bind_file_content_scope(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    reference: &EvidenceRef,
    scope: SourceReadScope,
) -> Result<SourceReadScope, FileServiceError> {
    if reference.kind() != EvidenceKind::File {
        return Err(FileServiceError::invalid_input(
            "a file reference is required",
        ));
    }
    if reference.case_id() != case.0 || scope.source().case_id != case.0 {
        return Err(FileServiceError::security(
            "file evidence belongs to another case",
        ));
    }
    let generation = reference
        .generation()
        .ok_or_else(|| FileServiceError::invalid_input("file generation is missing"))?;
    require_generation(&scope, generation)?;
    let local = reference
        .local_id()
        .ok_or_else(|| FileServiceError::invalid_input("file entry is missing"))?;
    let id = DataSourceId(scope.source().source_id.clone());
    let database = connection
        .database_path()
        .ok_or_else(|| FileServiceError::security("a bound case database is required"))?;
    if database.canonicalize()? != root.join("app.db").canonicalize()? {
        return Err(FileServiceError::security(
            "case database does not match the bound root",
        ));
    }
    let sources = DataSourceRepo::new(connection);
    let source_record = sources
        .find_by_id(case, &id)?
        .ok_or_else(|| FileServiceError::not_found("source does not belong to the active case"))?;
    let path = match source_record.kind {
        DataSourceKind::LogicalDirectory => {
            let source = scope.open_control_reader()?;
            let context = SourceReadContext::new_bound(&source, connection, root, scope.clone())?;
            Some(get_file_path_for_entry(context, local)?)
        }
        DataSourceKind::LogicalArchive => Some(sources.source_path(&id)?.into()),
        _ => None,
    };
    match path {
        Some(path) => scope.with_backing_files(&[path]).map_err(Into::into),
        None => Ok(scope),
    }
}
