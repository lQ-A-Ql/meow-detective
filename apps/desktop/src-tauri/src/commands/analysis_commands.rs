//! Data source analysis command facade.

mod case_overview;
mod classification;
mod external_evidence;
mod extraction;
mod import_batch;
mod queries;
mod support;

pub use case_overview::get_case_overview_snapshot;
pub use classification::get_file_classification_board;
pub use external_evidence::{list_external_evidence_sets, register_external_evidence_manifest};
pub use extraction::{
    get_browser_history_summary, get_email_extraction_summary, get_evtx_event_summary,
    get_linux_artifact_summary, get_plugin_family_entries, get_registry_extraction_summary,
    get_registry_structured_summary, list_plugin_modules, run_plugin_extraction,
};
pub use import_batch::{get_import_batch_summary, list_import_batches};
#[cfg(feature = "android")]
pub use queries::{get_android_device_info, get_android_package_summary};
pub use queries::{get_evidence_classification_summary, get_system_info};
