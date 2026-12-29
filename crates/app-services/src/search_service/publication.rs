use super::SearchError;
use domain::{evidence_lineage::GenerationRef, DataSourceId};
use persistence_source::runtime::SearchProjectionMarker;
use persistence_source::SourceReadSession;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_runtime::SourceReadScope;
use std::path::Path;

pub struct PublishedSearchInput {
    marker: SearchProjectionMarker,
    scope: SourceReadScope,
    control: SourceReadSession,
}

impl PublishedSearchInput {
    pub fn catalog_generation(&self) -> &GenerationRef {
        &self.marker.catalog_generation
    }

    pub fn validate_index(&self, generation: &str, schema: u32) -> Result<(), SearchError> {
        if self.marker.generation != generation || self.marker.schema_version != schema {
            return Err(SearchError::InputChanged);
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), SearchError> {
        persistence_source::instrumentation::record_search_input_validation();
        self.scope.validate_full()?;
        if import_core::projections::input_revision(&self.control)? != self.marker.input_revision {
            return Err(SearchError::InputChanged);
        }
        Ok(())
    }
}

pub fn resolve(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    source_id: &DataSourceId,
) -> Result<Option<PublishedSearchInput>, SearchError> {
    let path =
        persistence_source::control::registered_source_index_dir(connection, root, source_id)?;
    let guard = import_core::processing::acquire_search_index_read(&path)?;
    resolve_locked(connection, root, source_id, &path, &guard)
}

pub(super) fn resolve_locked(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    source_id: &DataSourceId,
    path: &Path,
    _guard: &import_core::processing::SearchIndexReadGuard,
) -> Result<Option<PublishedSearchInput>, SearchError> {
    persistence_source::instrumentation::record_search_input_resolution();
    if !path.try_exists()? {
        return Ok(None);
    }
    persistence_source::control::safe_existing_case_path(root, path)?;
    let source = persistence_source::runtime::open_source_read_only(root, &source_id.0)
        .map_err(|error| SearchError::Other(error.to_string()))?;
    let Some(marker) = source.search_projection_marker(&source.snapshot(), &source_id.0)? else {
        return Ok(None);
    };
    let case_id =
        persistence_sqlite::repositories::DataSourceRepo::new(connection).case_id(source_id)?;
    let (reference, _) = persistence_sqlite::repositories::SourceRevisionRepo::new(connection)
        .current(&case_id.0, &source_id.0)?;
    let scope = source_kernel::source_runtime::acquire_published_scope(root, &reference)?;
    let control = persistence_source::control::open_registered_source_db_read_only(
        connection, root, source_id,
    )?;
    if marker.catalog_generation != scope.generation_ref()?
        || marker.input_revision != import_core::projections::input_revision(&control)?
        || Path::new(&marker.index_path) != path
    {
        return Ok(None);
    }
    let (generation, schema) = ::search::SearchIndex::identity_from_path(path)
        .map_err(|error| SearchError::Index(error.to_string()))?;
    if marker.generation != generation || marker.schema_version != schema {
        return Ok(None);
    }
    let published = PublishedSearchInput {
        marker,
        scope,
        control,
    };
    published.validate()?;
    Ok(Some(published))
}

pub fn is_current(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    source_id: &DataSourceId,
) -> Result<bool, SearchError> {
    Ok(resolve(connection, root, source_id)?.is_some())
}
