use std::collections::BTreeSet;

use domain::{structure::SourceRevisionRef, CaseId, DataSourceId};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

use super::super::{ClusterServiceError, Result};

pub(super) fn validate(
    connection: &rusqlite::Connection,
    case: &CaseId,
    inputs: &[(u32, SourceRevisionRef)],
) -> Result<Vec<(u32, String)>> {
    if inputs.is_empty() {
        return Err(ClusterServiceError::IncompleteImportSet);
    }
    let sources = DataSourceRepo::new(connection);
    let revisions = SourceRevisionRepo::new(connection);
    let mut indices = BTreeSet::new();
    let mut identifiers = BTreeSet::new();
    let mut selected = Vec::with_capacity(inputs.len());
    for (index, reference) in inputs {
        if reference.case_id != case.0
            || !indices.insert(*index)
            || !identifiers.insert(reference.source_id.as_str())
        {
            return Err(ClusterServiceError::InvalidClusterId);
        }
        let source = DataSourceId(reference.source_id.clone());
        if sources.case_id(&source)? != *case {
            return Err(ClusterServiceError::InvalidClusterId);
        }
        revisions.require_current(reference)?;
        let storage = sources
            .find_storage(&source)?
            .ok_or(ClusterServiceError::IncompleteImportSet)?;
        if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
            return Err(ClusterServiceError::IncompleteImportSet);
        }
        selected.push((*index, source.0));
    }
    Ok(selected)
}
