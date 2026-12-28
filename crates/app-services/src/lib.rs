#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

//! Application services layer for the Forensics Workbench.
//!
//! This crate orchestrates backend business logic: case management, evidence
//! ingestion, filesystem enumeration, artifact/timeline/search analysis,
//! correlation, reporting, and case overviews. It sits between the Tauri
//! command layer and the domain/infrastructure crates, and owns the SQLite
//! case database schema through `persistence-sqlite`.

pub mod analysis;
mod application;
pub use application::*;
pub(crate) mod application_log_service;
pub(crate) mod artifact_service;
pub mod bitlocker_service;
pub(crate) mod capability_service;
pub(crate) mod carving_service;
mod case_overview;
pub(crate) mod case_projection_service;
pub(crate) mod case_service;
pub(crate) mod content_index_service;
pub(crate) mod correlation;
pub(crate) mod entity_resolution;
pub mod evidence;
pub(crate) mod evidence_tasks;
pub(crate) mod graph_service;
pub mod import;
pub(crate) mod infrastructure_graph_service;
pub(crate) mod job_service;
#[cfg(feature = "mcp")]
pub(crate) mod mcp_task_service;
pub(crate) mod nested_evidence_service;
pub(crate) mod post_import_service;
mod query_sources;
pub(crate) mod report;
pub(crate) mod result_query;
pub(crate) mod search_service;
pub(crate) mod settings_service;
pub(crate) mod storage_range_service;
pub(crate) mod storage_recovery_service;
pub(crate) mod structure_run_capabilities;
pub(crate) mod structure_unlocked_import_service;
pub(crate) mod timeline_service;

pub mod cases;
pub mod graph;
pub mod investigation;
pub mod search;
pub mod tasks;

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

mod case_file_operations;
mod case_query_operations;
#[cfg(feature = "mcp")]
mod case_submission_operations;
mod case_task_operations;

/// Stateless application entry point for case-scoped adapters.
pub struct CaseOperations;
