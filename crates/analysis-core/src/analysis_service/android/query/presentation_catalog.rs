use crate::analysis_service::AnalysisServiceError;
use domain::FileEntry;
use persistence_source::repositories::file_repo::FileRepo;
use rusqlite::Connection;

pub(super) struct PresentationCatalog {
    pub(super) restrictions: Vec<FileEntry>,
    apks: Vec<(String, FileEntry)>,
}

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/android/presentation_catalog.rs"]
mod tests;

impl PresentationCatalog {
    pub(super) fn load(connection: &Connection) -> Result<Self, AnalysisServiceError> {
        let mut catalog = Self {
            restrictions: Vec::new(),
            apks: Vec::new(),
        };
        FileRepo::new(connection).visit_all(None, |entry| {
            if entry.deleted || entry.is_directory() {
                return Ok(());
            }
            let path = entry.path.replace('\\', "/").to_ascii_lowercase();
            if path.ends_with("package-restrictions.xml") {
                catalog.restrictions.push(entry);
            } else if path.ends_with(".apk") || entry.name.to_ascii_lowercase().ends_with(".apk") {
                catalog.apks.push((path, entry));
            }
            Ok(())
        })?;
        catalog
            .restrictions
            .sort_by_key(|entry| entry.path.to_ascii_lowercase());
        Ok(catalog)
    }

    pub(super) fn apk(&self, code_path: &str) -> Option<&FileEntry> {
        let path = code_path.trim_end_matches('/');
        let normalized = path.trim_start_matches('/').to_ascii_lowercase();
        for variant in std::iter::once(normalized.as_str()).chain(normalized.strip_prefix("data/"))
        {
            if variant.ends_with(".apk") {
                if let Some(apk) = self.exact(variant) {
                    return Some(apk);
                }
            } else if let Some(apk) = self
                .exact(&format!("{variant}/base.apk"))
                .or_else(|| self.directory(variant))
            {
                return Some(apk);
            }
        }
        let leaf = path.rsplit('/').next().filter(|leaf| !leaf.is_empty())?;
        self.exact(&format!("{leaf}/base.apk"))
            .or_else(|| self.directory(leaf))
    }

    fn exact(&self, path: &str) -> Option<&FileEntry> {
        let expected = path
            .trim_start_matches('/')
            .replace('\\', "/")
            .to_ascii_lowercase();
        self.apks
            .iter()
            .find(|(path, _)| path.trim_start_matches('/').ends_with(&expected))
            .map(|(_, entry)| entry)
    }

    fn directory(&self, directory: &str) -> Option<&FileEntry> {
        let prefix = format!(
            "{}/",
            directory
                .trim_start_matches('/')
                .replace('\\', "/")
                .to_ascii_lowercase()
        );
        self.apks
            .iter()
            .find(|(path, entry)| {
                path.starts_with(&prefix) && entry.name.to_ascii_lowercase().ends_with(".apk")
            })
            .map(|(_, entry)| entry)
    }
}
