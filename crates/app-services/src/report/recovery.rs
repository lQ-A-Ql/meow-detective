use super::ReportError;
use domain::CaseId;
use persistence_sqlite::repositories::report_repo::ReportRepo;
use std::path::{Component, Path};

/// Case opening owns recovery before new report work is admitted.
pub fn recover_reports_for_case(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    root: &Path,
    case: &CaseId,
) -> Result<u64, ReportError> {
    let repo = ReportRepo::new(connection);
    let mut after = String::new();
    let mut recovered = 0;
    loop {
        let ids = repo.running_ids(&case.0, &after)?;
        if ids.is_empty() {
            return Ok(recovered);
        }
        for id in ids {
            let record = repo
                .find_by_id(&case.0, &id)?
                .ok_or_else(|| ReportError::NotFound("running report record".into()))?;
            let path = Path::new(&record.file_name);
            if path.components().count() != 1
                || !matches!(path.components().next(), Some(Component::Normal(_)))
            {
                return Err(ReportError::Other("invalid report file name".into()));
            }
            let destination =
                persistence_source::control::path_safety::safe_case_managed_destination(
                    root,
                    &root.join("reports").join(path),
                )?;
            match std::fs::remove_file(&destination) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            let prefix = format!(".report-{id}-");
            for entry in
                std::fs::read_dir(destination.parent().expect("validated report directory"))?
            {
                let entry = entry?;
                if entry.file_name().to_string_lossy().starts_with(&prefix) {
                    std::fs::remove_file(entry.path())?;
                }
            }
            repo.fail(&id, "failed", "REPORT_INTERRUPTED", "报告生成进程已经中断")?;
            after = id;
            recovered += 1;
        }
    }
}
