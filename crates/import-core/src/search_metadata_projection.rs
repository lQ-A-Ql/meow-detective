//! Source and generation scoped metadata conversion. Evidence content is never read here.
use domain::{DataSourceId, FileEntry};
use search::SearchFileDocument;
use transport::CommandError;

pub use persistence_source::runtime::search_marker::SearchProjectionMarker;

pub fn publish_generation(
    connection: &rusqlite::Connection,
    source_id: &DataSourceId,
    index_path: &std::path::Path,
    generation: &str,
    schema_version: u32,
) -> Result<(), crate::import_analysis::ImportAnalysisError> {
    use persistence_source::fjall::{
        encode_key, KeyPart, KeyspaceName, PersistMode, VersionedEnvelope,
    };
    let revision =
        persistence_sqlite::repositories::source_meta_repo::SourceMetaRepo::new(connection)
            .read_revision(
                persistence_sqlite::repositories::source_meta_repo::SEARCH_INPUT_REVISION_KEY,
            )?;
    let marker = SearchProjectionMarker {
        source_id: source_id.0.clone(),
        input_revision: revision.to_string(),
        generation: generation.into(),
        schema_version,
        index_path: index_path.to_string_lossy().into_owned(),
    };
    let envelope = VersionedEnvelope::from_serializable(
        "search_projection_generation",
        1,
        format!("search:{}", source_id.0),
        &source_id.0,
        1,
        &marker,
    )
    .map_err(|error| crate::import_analysis::ImportAnalysisError::Other(error.to_string()))?;
    let key = encode_key("search", &[KeyPart::Text(source_id.0.clone())])
        .map_err(|error| crate::import_analysis::ImportAnalysisError::Other(error.to_string()))?;
    source_kernel::source_db::open_fjall_source_for_build(connection, source_id)?
        .write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)
        .map_err(|error| crate::import_analysis::ImportAnalysisError::Other(error.to_string()))?;
    Ok(())
}

pub struct MetadataProjection<'a> {
    source: &'a DataSourceId,
    revision: String,
}

impl<'a> MetadataProjection<'a> {
    pub fn new(source: &'a DataSourceId, revision: String) -> Self {
        Self { source, revision }
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn validate(&self, source: &DataSourceId, revision: &str) -> Result<(), CommandError> {
        if source != self.source || revision != self.revision || revision.is_empty() {
            return Err(CommandError::security("Search projection input changed"));
        }
        Ok(())
    }

    pub fn entry(&self, entry: &FileEntry) -> Result<SearchFileDocument, CommandError> {
        self.validate(&entry.data_source_id, &self.revision)?;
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
