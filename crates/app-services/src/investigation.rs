//! Named application capabilities for investigation.

pub use crate::notebook_service::{
    add_citation, create_entry, get_thread, list_entries, list_steps, record_step, update_entry,
    NotebookError, NotebookPage,
};

pub use crate::report::{
    export_report_for_case, get_report_history, read_report_document_for_case,
    recover_reports_for_case, save_report_for_case, ReportError, ReportExportContext,
    ReportReadContext,
};

pub use crate::ledger_service::{
    get_proof, get_proof_for_db, seal_next_batch, seal_next_batch_for_db, LedgerPageRequest,
    LedgerService, LedgerServiceError, LedgerSnapshot,
};
