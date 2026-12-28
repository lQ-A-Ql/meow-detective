pub mod analysis_commands;
pub mod app_update_commands;
pub mod application_log_commands;
pub mod artifact_commands;
pub mod bitlocker_commands;
pub mod capability_commands;
pub mod carving_commands;
pub mod case_commands;
pub(crate) mod command_support;
pub mod deleted_recovery_commands;
pub mod digest_commands;
pub mod disk_commands;
#[cfg(feature = "emulation")]
pub mod emulation_commands;
pub(crate) mod event_commands;
pub mod evidence_lineage_query;
pub mod evidence_task_commands;
pub mod file_commands;
pub mod graph_commands;
pub mod hex_search_commands;
pub mod import;
pub mod infrastructure_commands;
pub mod job_commands;
#[cfg(feature = "mcp")]
pub mod mcp_commands;
#[cfg(feature = "mount")]
pub mod mount_commands;
pub mod plugin_action_commands;
pub mod registry_browser_commands;
pub mod report_commands;
pub mod search_commands;
pub mod settings_commands;
pub mod storage_recovery_commands;
pub mod structure_run_control;
pub mod structure_run_queries;
pub mod timeline_commands;

mod protobuf;
#[cfg(test)]
#[path = "../../tests/unit/commands/benchmarks/mod.rs"]
mod tests;
