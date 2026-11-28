use std::{collections::BTreeMap, path::PathBuf};

use domain::{
    structure::{SourceRevisionRef, StorageObjectVersion},
    DataSourceId, DataSourceKind,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundMappingSource {
    pub source: SourceRevisionRef,
    pub logical_size: u64,
    pub acquisition_id: String,
    pub content_sha256: Option<String>,
}

pub(crate) fn bind_version_sources(
    connection: &rusqlite::Connection,
    version: &StorageObjectVersion,
    inputs: &[(PathBuf, DataSourceKind)],
) -> Result<BTreeMap<PathBuf, BoundMappingSource>, super::TargetAccessError> {
    let sources = DataSourceRepo::new(connection);
    let revisions = SourceRevisionRepo::new(connection);
    let mut parents = Vec::<(PathBuf, DataSourceKind, SourceRevisionRef)>::new();
    for parent in &version.parent_source_revisions {
        revisions.require_current(parent)?;
        let id = DataSourceId(parent.source_id.clone());
        if sources.case_id(&id)?.0 != parent.case_id {
            return Err(super::TargetAccessError::UnsupportedTarget);
        }
        let path = PathBuf::from(sources.source_path(&id)?).canonicalize()?;
        parents.push((path, sources.source_kind(&id)?, parent.clone()));
    }
    let mut result = BTreeMap::new();
    for (path, kind) in inputs {
        let path = path.canonicalize()?;
        let mut candidates = parents
            .iter()
            .filter(|(known, source_kind, _)| *known == path && *source_kind == *kind);
        let (_, _, parent) = candidates
            .next()
            .ok_or(super::TargetAccessError::UnsupportedTarget)?;
        if candidates.next().is_some() {
            return Err(super::TargetAccessError::UnsupportedTarget);
        }
        let (_, content) = revisions.current(&parent.case_id, &parent.source_id)?;
        if result
            .insert(
                path,
                BoundMappingSource {
                    source: parent.clone(),
                    logical_size: content.logical_size,
                    acquisition_id: content.acquisition_id.0,
                    content_sha256: content.logical_sha256,
                },
            )
            .is_some()
        {
            return Err(super::TargetAccessError::UnsupportedTarget);
        }
    }
    Ok(result)
}
