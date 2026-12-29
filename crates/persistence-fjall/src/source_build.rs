use crate::errors::{FjallStorageError, Result};
use std::path::{Path, PathBuf};

pub const SOURCES_DIRECTORY: &str = "sources";
pub const SOURCE_BUILD_DIRECTORY_PREFIX: &str = "source.fjall.build.";
pub const SOURCE_PUBLISHED_DIRECTORY_NAME: &str = "source.fjall";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceBuildLayout {
    root: PathBuf,
    source_id: String,
    attempt_id: String,
    build_name: String,
    published_name: String,
}

impl SourceBuildLayout {
    pub fn for_case_source(
        case_root: impl AsRef<Path>,
        source_id: &str,
        attempt_id: &str,
    ) -> Result<Self> {
        validate_component(source_id)?;
        validate_component(attempt_id)?;
        Ok(Self {
            root: case_root.as_ref().join(SOURCES_DIRECTORY).join(source_id),
            source_id: source_id.to_owned(),
            attempt_id: attempt_id.to_owned(),
            build_name: format!("{SOURCE_BUILD_DIRECTORY_PREFIX}{attempt_id}"),
            published_name: SOURCE_PUBLISHED_DIRECTORY_NAME.to_owned(),
        })
    }

    pub fn build_path(&self) -> PathBuf {
        self.root.join(&self.build_name)
    }

    pub fn published_path(&self) -> PathBuf {
        self.root.join(&self.published_name)
    }

    pub fn source_id(&self) -> &str {
        &self.source_id
    }

    pub fn attempt_id(&self) -> &str {
        &self.attempt_id
    }
}

fn validate_component(value: &str) -> Result<()> {
    if value.is_empty() || value == "." || value == ".." || value.contains(['/', '\\', ':']) {
        return Err(FjallStorageError::InvalidBuildPath(value.to_owned()));
    }
    Ok(())
}
