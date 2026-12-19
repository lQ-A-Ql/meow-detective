//! Named application capabilities for investigation.

pub use crate::report::{
    export_report_for_case, export_report_for_job, get_report_history,
    read_report_document_for_case, recover_reports_for_case, save_report_for_case, ReportError,
    ReportExportContext, ReportReadContext,
};
