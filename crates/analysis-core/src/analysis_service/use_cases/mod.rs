#[cfg(feature = "android")]
mod android;
#[cfg(not(feature = "android"))]
mod android_unavailable;
mod candidate_execution;
mod candidate_reader;
mod classification;
mod completion;
mod evidence;
mod extraction;
mod extraction_progress;
mod generation_gc;
mod parallel_reads;
mod queries;
mod result_read;
mod runtime;
mod source;
mod system_info;

#[cfg(feature = "android")]
pub use android::{
    get_source_android_device_info, get_source_android_package_summary, run_bound_android_analysis,
};
#[cfg(not(feature = "android"))]
pub use android_unavailable::{
    get_source_android_device_info, get_source_android_package_summary, run_bound_android_analysis,
};
pub use classification::{classify_source_files, get_file_classification_board};
pub use evidence::get_source_evidence_summary;
pub use extraction::run_bound_analysis;
pub use queries::{
    get_source_browser_summary, get_source_email_summary, get_source_evtx_summary,
    get_source_linux_summary, get_source_linux_system_config_page,
    get_source_plugin_family_entries, get_source_plugin_modules,
    get_source_registry_structured_summary, get_source_registry_summary,
};
pub use result_read::current_artifacts_receipt;
pub use runtime::AnalysisSourceReadRuntime;
pub use source::AnalysisSource;
pub use system_info::get_source_system_info;
