use std::path::{Path, PathBuf};

use super::NativeProcessingError;

pub(super) struct ContentIndexWorkspace {
    current: PathBuf,
    build: PathBuf,
    published: bool,
}

impl ContentIndexWorkspace {
    pub fn new(metadata_index: &Path) -> Self {
        let current = persistence_source::control::source_content_index_dir(metadata_index);
        let build = current.with_extension(format!("native-{}", uuid::Uuid::new_v4()));
        Self {
            current,
            build,
            published: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.build
    }

    pub fn publish(&mut self) -> Result<(), NativeProcessingError> {
        import_core::processing::replace_index_generation(&self.build, &self.current)?;
        self.published = true;
        Ok(())
    }
}

impl Drop for ContentIndexWorkspace {
    fn drop(&mut self) {
        if self.published || !self.build.exists() {
            return;
        }
        if let Err(error) = std::fs::remove_dir_all(&self.build) {
            tracing::warn!(error = %error, "Could not remove an unpublished content index");
        }
    }
}
