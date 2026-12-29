use std::path::Path;
use tantivy::{schema::Schema, Index, ReloadPolicy};
use thiserror::Error;

use super::file_schema::{build_search_schema, register_file_tokenizers};
use super::index_identity::SearchIndexIdentity;
use super::retry_directory::RetryMmapDirectory;

#[derive(Debug, Error)]
pub enum IndexError {
    #[error("Tantivy error: {0}")]
    Tantivy(#[from] tantivy::TantivyError),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Query error: {0}")]
    Query(String),
    #[error("Schema error: {0}")]
    Schema(String),
    #[error("Search index identity error: {0}")]
    Identity(String),
}

pub type Result<T> = std::result::Result<T, IndexError>;

pub struct SearchIndex {
    pub(super) index: Index,
    pub(super) schema: Schema,
    pub(super) identity: SearchIndexIdentity,
}

impl SearchIndex {
    pub fn create(path: &Path) -> Result<Self> {
        let schema = build_search_schema();

        std::fs::create_dir_all(path)?;
        let directory = RetryMmapDirectory::open(path)
            .map_err(|e| IndexError::Io(std::io::Error::other(e.to_string())))?;
        let index_exists = Index::exists(&directory)
            .map_err(|error| IndexError::Io(std::io::Error::other(error.to_string())))?;
        let (index, identity) = if index_exists {
            let index = Index::open(directory)?;
            let identity = SearchIndexIdentity::load(path)?;
            (index, identity)
        } else {
            let index = Index::open_or_create(directory, schema)?;
            let identity = SearchIndexIdentity::create(path)?;
            (index, identity)
        };
        register_file_tokenizers(&index)?;
        let schema = index.schema();

        Ok(Self {
            index,
            schema,
            identity,
        })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let directory = RetryMmapDirectory::open(path)
            .map_err(|e| IndexError::Io(std::io::Error::other(e.to_string())))?;
        let index = Index::open(directory)?;
        register_file_tokenizers(&index)?;
        let schema = index.schema();
        let identity = SearchIndexIdentity::load(path)?;
        Ok(Self {
            index,
            schema,
            identity,
        })
    }

    pub fn snapshot_opstamp(&self) -> Result<u64> {
        Ok(self.index.load_metas()?.opstamp)
    }

    pub fn document_count(&self) -> Result<u64> {
        let reader = self
            .index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        Ok(reader.searcher().num_docs())
    }

    pub fn generation(&self) -> &str {
        self.identity.generation()
    }

    pub fn schema_version(&self) -> u32 {
        self.identity.schema_version()
    }

    pub(super) fn validate_text_field(
        &self,
        name: &str,
        indexed: bool,
        stored: bool,
        fast: bool,
    ) -> Result<()> {
        let field = self
            .schema
            .get_field(name)
            .map_err(|_| IndexError::Schema(format!("missing {name} field")))?;
        let entry = self.schema.get_field_entry(field);
        if !entry.field_type().is_str() {
            return Err(IndexError::Schema(format!("{name} field must be a string")));
        }
        if indexed && !entry.is_indexed() {
            return Err(IndexError::Schema(format!("{name} field must be indexed")));
        }
        if stored && !entry.is_stored() {
            return Err(IndexError::Schema(format!("{name} field must be stored")));
        }
        if fast && !entry.is_fast() {
            return Err(IndexError::Schema(format!(
                "{name} field must be a fast field"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/indexer/tantivy_writer.rs"]
mod tests;
