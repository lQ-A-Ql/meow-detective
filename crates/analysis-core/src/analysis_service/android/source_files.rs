use domain::FileEntry;
use persistence_source::SourceReadAccess;

use crate::analysis_service::candidates::collect_file_entries;
use crate::analysis_service::AnalysisServiceError;
use evidence_access::file_service::SourceReadContext;

pub(super) struct SourceFiles {
    entries: Vec<(FileEntry, String)>,
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/android/source_files.rs"]
mod tests;

impl SourceFiles {
    pub(super) fn load(
        conn: &(impl SourceReadAccess + ?Sized),
    ) -> Result<Self, AnalysisServiceError> {
        let entries = collect_file_entries(conn)?
            .into_iter()
            .map(|entry| {
                let normalized = entry.path.to_ascii_lowercase().replace('\\', "/");
                (entry, normalized)
            })
            .collect();
        Ok(Self { entries })
    }

    fn find_first_candidate(&self, suffixes: &[&str]) -> Option<FileEntry> {
        suffixes.iter().find_map(|suffix| {
            self.entries
                .iter()
                .filter(|(_, normalized)| normalized.ends_with(suffix))
                .min_by_key(|(entry, _)| {
                    (
                        entry.deleted,
                        !infrastructure::paths::evidence_relative_path(&entry.path)
                            .trim_start_matches('/')
                            .eq_ignore_ascii_case(&suffix.replace('\\', "/")),
                        entry.path.len(),
                        entry.id.0.clone(),
                    )
                })
                .map(|(entry, _)| entry.clone())
        })
    }
}

pub(super) fn read_first_available_file(
    files: &SourceFiles,
    source_reader: &mut SourceReadContext<'_>,
    suffixes: &[&str],
    limit: usize,
    warnings: &mut Vec<String>,
    scanned_file_count: &mut u64,
) -> Result<Option<(FileEntry, Vec<u8>)>, AnalysisServiceError> {
    let Some(entry) = files.find_first_candidate(suffixes) else {
        return Ok(None);
    };
    if entry.encrypted {
        warnings.push(format!("{} is encrypted and was not read", entry.path));
        return Ok(None);
    }
    let Some(entry_size) = entry.size else {
        warnings.push(format!(
            "{} has no catalog size and was not read",
            entry.path
        ));
        return Ok(None);
    };
    if entry_size > limit as u64 {
        warnings.push(format!(
            "{} exceeds the {} byte analysis limit",
            entry.path, limit
        ));
        return Ok(None);
    }
    *scanned_file_count = scanned_file_count.saturating_add(1);
    match source_reader.read_file_header_by_id(&entry.id, limit) {
        Ok(bytes) if bytes.len() as u64 == entry_size => Ok(Some((entry, bytes))),
        Ok(bytes) => {
            warnings.push(format!(
                "{} read length mismatch: catalog={} bytes, read={} bytes",
                entry.path,
                entry_size,
                bytes.len()
            ));
            Ok(None)
        }
        Err(error) => {
            warnings.push(format!("{} could not be read: {error}", entry.path));
            Ok(None)
        }
    }
}
