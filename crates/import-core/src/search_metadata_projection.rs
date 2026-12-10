//! Source and generation scoped metadata conversion. Evidence content is never read here.
use domain::{evidence_lineage::GenerationRef, DataSourceId, FileEntry};
use search::SearchFileDocument;
use source_kernel::source_runtime::read_scope::SourceReadScope;

pub use persistence_source::runtime::search_marker::{
    SearchProjectionMarker, SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
};

pub fn publish_generation(
    connection: &rusqlite::Connection,
    scope: &SourceReadScope,
    index_path: &std::path::Path,
    input_revision: &str,
    index_generation: &str,
    schema_version: u32,
) -> Result<(), crate::import_analysis::ImportAnalysisError> {
    let database = connection.path().ok_or_else(|| {
        crate::import_analysis::ImportAnalysisError::Persistence(
            persistence_sqlite::DbError::System("search source database path is missing".into()),
        )
    })?;
    let writer = persistence_source::control::opening::open_existing_source_database(
        std::path::Path::new(database),
    )?;
    publish_with_writer(
        &writer,
        scope,
        index_path,
        input_revision,
        index_generation,
        schema_version,
    )
}

fn publish_with_writer(
    connection: &rusqlite::Connection,
    scope: &SourceReadScope,
    index_path: &std::path::Path,
    input_revision: &str,
    index_generation: &str,
    schema_version: u32,
) -> Result<(), crate::import_analysis::ImportAnalysisError> {
    use persistence_source::fjall::{
        encode_key, KeyPart, KeyspaceName, PersistMode, VersionedEnvelope,
    };
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)?;
    scope.validate_full()?;
    let source_id = DataSourceId(scope.source().source_id.clone());
    let projection = MetadataProjection::new(scope, input_revision.to_owned())?;
    projection
        .validate(&source_id, &self::input_revision(&transaction)?)
        .map_err(|error| crate::import_analysis::ImportAnalysisError::Other(error.to_string()))?;
    let marker = SearchProjectionMarker {
        catalog_generation: projection.catalog_generation,
        input_revision: input_revision.into(),
        generation: index_generation.into(),
        schema_version,
        index_path: index_path.to_string_lossy().into_owned(),
    };
    let envelope = VersionedEnvelope::from_serializable(
        "search_projection_generation",
        SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
        format!("search:{}", source_id.0),
        &source_id.0,
        1,
        &marker,
    )
    .map_err(|error| crate::import_analysis::ImportAnalysisError::Other(error.to_string()))?;
    let key = encode_key("search", &[KeyPart::Text(source_id.0.clone())])
        .map_err(|error| crate::import_analysis::ImportAnalysisError::Other(error.to_string()))?;
    persistence_source::runtime::open_source_for_build(&transaction, &source_id)?
        .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
        .map_err(|error| crate::import_analysis::ImportAnalysisError::Other(error.to_string()))?;
    scope.validate_full()?;
    transaction.commit()?;
    Ok(())
}

pub fn input_revision(
    connection: &rusqlite::Connection,
) -> Result<String, persistence_sqlite::DbError> {
    use persistence_sqlite::repositories::source_meta_repo::{
        SourceMetaRepo, SEARCH_INPUT_REVISION_KEY,
    };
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
