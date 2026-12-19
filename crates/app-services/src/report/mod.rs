mod digest_writer;
mod document;
mod error;
mod export;
mod history;
mod lineage;
mod recovery;
mod saving;
mod selection;

use domain::report::ExportReportRequest;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub use error::ReportError;
pub use export::{export_report_for_case, export_report_for_job};
pub use history::get_report_history;
pub use recovery::recover_reports_for_case;
pub use saving::save_report_for_case;

pub struct ReportExportContext<'a> {
    pub connection: &'a mut persistence_sqlite::CaseWriteSession,
    pub case: &'a domain::CaseMeta,
    pub case_root: &'a Path,
    pub request: &'a ExportReportRequest,
    pub cancel: &'a AtomicBool,
}

pub struct ReportReadContext<'a> {
    pub connection: persistence_sqlite::CaseReadView<'a>,
    pub case: &'a domain::CaseMeta,
    pub case_root: &'a Path,
    pub request: &'a ExportReportRequest,
    pub cancel: &'a AtomicBool,
}

impl ReportExportContext<'_> {
    fn read(&self) -> ReportReadContext<'_> {
        use persistence_sqlite::CaseReadAccess;
        ReportReadContext {
            connection: self.connection.read(),
            case: self.case,
            case_root: self.case_root,
            request: self.request,
            cancel: self.cancel,
        }
    }
}

fn ensure_active(cancel: &AtomicBool) -> Result<(), ReportError> {
    if cancel.load(Ordering::Acquire) {
        return Err(ReportError::Cancelled);
    }
    Ok(())
}

pub fn read_report_document_for_case(
    context: &ReportReadContext<'_>,
) -> Result<domain::report::ReportDocument, ReportError> {
    if context.request.case_id != context.case.id.0 {
        return Err(ReportError::NotFound(
            "report case does not match its context".into(),
        ));
    }
    document::load(context, None)
}

#[cfg(test)]
#[path = "../../tests/unit/report/mod.rs"]
mod tests;
