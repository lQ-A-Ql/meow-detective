use std::{collections::BTreeMap, path::PathBuf};

use domain::{
    structure::{
        canonical_identity, BackingVersionRef, SourceCaptureRef, SourceRevisionRef,
        StorageObjectVersion,
    },
    DataSourceId, DataSourceKind,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoundMappingSource {
    pub source: SourceRevisionRef,
    pub source_kind: DataSourceKind,
    pub logical_size: u64,
    pub acquisition_id: String,
    pub content_sha256: Option<String>,
}

pub(super) fn backing_version(
    source: &BoundMappingSource,
    manifest_blake3: &str,
) -> Result<BackingVersionRef, super::RegisteredMappingError> {
    Ok(BackingVersionRef::new(
        SourceCaptureRef::new(
            source.source.clone(),
            domain::structure::AcquisitionId(source.acquisition_id.clone()),
        )?,
        canonical_identity(
            "source-content-instance-v1",
            &(&source.source, manifest_blake3),
        )?,
        Some(manifest_blake3.into()),
        canonical_identity(
            "source-content-change-v1",
            &(&source.source, manifest_blake3),
        )?,
    )?)
}

pub(crate) fn bind_version_sources(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
        let path = crate::source_runtime::CollectionInput::registered_locator(connection, &id)?;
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
                    source_kind: kind.clone(),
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
