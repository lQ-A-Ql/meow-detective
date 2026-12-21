//! Source and generation scoped metadata conversion. Evidence content is never read here.
use domain::{evidence_lineage::GenerationRef, DataSourceId, FileEntry};
use persistence_source::{SourceReadAccess, SourceWriteSession};
use search::SearchFileDocument;
use source_kernel::source_runtime::SourceReadScope;

pub use persistence_source::runtime::SearchProjectionMarker;
pub use persistence_source::runtime::SEARCH_PROJECTION_MARKER_SCHEMA_VERSION;

pub fn publish_generation(
    connection: &(impl SourceReadAccess + ?Sized),
    scope: &SourceReadScope,
    index_path: &std::path::Path,
    input_revision: &str,
    index_generation: &str,
    schema_version: u32,
) -> Result<SearchProjectionMarker, crate::import_analysis::ImportAnalysisError> {
    let database = connection.database_path().ok_or_else(|| {
        crate::import_analysis::ImportAnalysisError::Persistence(
            persistence_sqlite::DbError::System("search source database path is missing".into()),
        )
    })?;
    let mut writer = SourceWriteSession::open_existing_at_path(&database)?;
    publish_with_writer(
        &mut writer,
        scope,
        index_path,
        input_revision,
        index_generation,
        schema_version,
    )
}

fn publish_with_writer(
    connection: &mut SourceWriteSession,
    scope: &SourceReadScope,
    index_path: &std::path::Path,
    input_revision: &str,
    index_generation: &str,
    schema_version: u32,
) -> Result<SearchProjectionMarker, crate::import_analysis::ImportAnalysisError> {
    connection.with_immediate_tx(|transaction| {
        scope.validate_full()?;
        let source_id = DataSourceId(scope.source().source_id.clone());
        let projection = MetadataProjection::new(scope, input_revision.to_owned())?;
        projection
            .validate(&source_id, &self::input_revision(transaction)?)
            .map_err(|error| {
                crate::import_analysis::ImportAnalysisError::Other(error.to_string())
            })?;
        let marker = SearchProjectionMarker {
            catalog_generation: projection.catalog_generation,
            input_revision: input_revision.into(),
            generation: index_generation.into(),
            schema_version,
            index_path: index_path.to_string_lossy().into_owned(),
        };
        let source = persistence_source::runtime::open_source_for_build(transaction, &source_id)?;
        persistence_source::store::publish_search_projection_marker(&source, &source_id.0, &marker)
            .map_err(|error| {
                crate::import_analysis::ImportAnalysisError::Other(error.to_string())
            })?;
        scope.validate_full()?;
        Ok(marker)
    })
}

pub fn input_revision(
    connection: &(impl SourceReadAccess + ?Sized),
) -> Result<String, persistence_sqlite::DbError> {
    use persistence_source::repositories::SourceMetaRepo;
    use persistence_source::repositories::SEARCH_INPUT_REVISION_KEY;
    SourceMetaRepo::new(connection)
        .read_revision(SEARCH_INPUT_REVISION_KEY)
        .map(|revision| revision.to_string())
}

pub struct MetadataProjection {
    catalog_generation: GenerationRef,
    input_revision: String,
}

#[derive(Debug, thiserror::Error)]
#[error("search projection input changed")]
pub struct MetadataProjectionInputChanged;

impl domain::error::ServiceErrorCategory for MetadataProjectionInputChanged {
    fn category(&self) -> domain::error::ErrorCategory {
        domain::error::ErrorCategory::Validation
    }
}

impl MetadataProjection {
    pub fn new(scope: &SourceReadScope, input_revision: String) -> std::io::Result<Self> {
        Ok(Self {
            catalog_generation: scope.generation_ref()?,
            input_revision,
        })
    }

    pub fn catalog_generation(&self) -> &GenerationRef {
        &self.catalog_generation
    }

    pub fn revision(&self) -> &str {
        &self.input_revision
    }

    pub fn validate(
        &self,
        source: &DataSourceId,
        revision: &str,
    ) -> Result<(), MetadataProjectionInputChanged> {
        if source.0 != self.catalog_generation.source_revision().source_id
            || revision != self.input_revision
        {
            return Err(MetadataProjectionInputChanged);
        }
        Ok(())
    }

    pub fn entry(
        &self,
        entry: &FileEntry,
    ) -> Result<SearchFileDocument, MetadataProjectionInputChanged> {
        self.validate(&entry.data_source_id, &self.input_revision)?;
        Ok(SearchFileDocument {
            file_id: entry.id.0.clone(),
            path: entry.path.clone(),
            name: entry.name.clone(),
            extension: entry.ext.clone().unwrap_or_default(),
            entry_type: if entry.is_file() { "file" } else { "directory" }.into(),
            size: entry.size,
            modified_at: entry.modified_at.map(|time| time.timestamp_millis()),
            deleted: entry.deleted,
            hidden: entry.hidden,
            system: entry.system,
            encrypted: entry.encrypted,
        })
    }
}

#[cfg(test)]
#[path = "../tests/unit/search_metadata_projection.rs"]
mod tests;
