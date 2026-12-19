use super::ReportError;
use domain::report::{ReportHistoryItem, ReportStatus};
use persistence_sqlite::repositories::ReportRecord;
use persistence_sqlite::repositories::ReportRepo;
use persistence_sqlite::CaseReadAccess;

pub fn get_report_history(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<ReportHistoryItem>, ReportError> {
    ReportRepo::new(connection)
        .list_by_case(case_id)?
        .into_iter()
        .map(from_record)
        .collect()
}

pub(super) fn from_record(record: ReportRecord) -> Result<ReportHistoryItem, ReportError> {
    let status = match record.status.as_str() {
        "running" => ReportStatus::Running,
        "completed" => ReportStatus::Completed,
        "failed" => ReportStatus::Failed,
        "cancelled" => ReportStatus::Cancelled,
        _ => return Err(ReportError::Other("invalid report history status".into())),
    };
    let error_code = record.public_error_code().map(str::to_owned);
    Ok(ReportHistoryItem {
        id: record.id,
        file_name: record.file_name,
        created_by: record.created_by,
        created_at: record.created_at,
        status,
        progress: record.progress,
        request: serde_json::from_str(&record.request_json)
            .map_err(|error| ReportError::Other(error.to_string()))?,
        error_code,
        error_message: record.error_message,
        file_size: record.file_size,
        sha256: record.sha256,
    })
}
