use super::ReportError;
use domain::CaseId;
use persistence_source::control::safe_case_managed_destination;
use persistence_sqlite::repositories::ReportRepo;
use std::io;
use std::path::{Component, Path};

/// Case opening owns recovery before new report work is admitted.
/// Counts fully cleaned reports. Pending rows are retried on the next open.
pub fn recover_reports_for_case(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    root: &Path,
    case: &CaseId,
) -> Result<u64, ReportError> {
    let repo = ReportRepo::new(connection);
    let mut after = String::new();
    let mut recovered = 0;
    loop {
        let candidates = repo.recovery_candidates(&case.0, &after)?;
        if candidates.is_empty() {
            return Ok(recovered);
        }
        let directory = safe_case_managed_destination(root, &root.join("reports"))?;
        for (id, file_name) in candidates {
            let path = Path::new(&file_name);
            if path.components().count() != 1
                || !matches!(path.components().next(), Some(Component::Normal(_)))
                || file_name.contains(['/', '\\', ':', '\0'])
            {
                return Err(ReportError::Other("invalid report file name".into()));
            }
            let destination = safe_case_managed_destination(root, &directory.join(path))?;
            let cleanup = cleanup_files(&directory, &destination, &id);
            repo.record_interruption(&case.0, &id, cleanup.is_err())?;
            match cleanup {
                Ok(()) => recovered += 1,
                Err(error) => tracing::warn!(
                    report_id = %id, kind = ?error.kind(),
                    "Interrupted report cleanup deferred until next case open"
                ),
            }
            after = id;
        }
    }
}

fn cleanup_files(directory: &Path, destination: &Path, id: &str) -> io::Result<()> {
    let output = remove_if_present(destination);
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return output,
        Err(error) => return Err(error),
    };
    let prefix = format!(".report-{id}-");
    let mut result = output;
    for entry in entries {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            result = result.and(remove_if_present(&entry.path()));
        }
    }
    result
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
