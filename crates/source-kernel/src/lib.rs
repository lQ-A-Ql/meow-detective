//! Storage, connection, and resource kernel shared by application services.
//!
//! This crate owns the business-neutral foundation of the application-service
//! layer: case connections, source ready-state routing,
//! process resource budgets and admission,
//! source publication leases and scoped background task execution.

pub(crate) mod active_case;
pub(crate) mod artifact_storage_service;
pub(crate) mod connection;
pub(crate) mod derived_source_catalog;
pub(crate) mod performance;
pub(crate) mod processing_phase_service;
use reader_budget::{resource_budget, runtime_resources};
pub mod resources;
pub mod source_db;
pub mod source_runtime;
pub mod storage;
pub(crate) mod storage_manifest;
pub(crate) mod structure_run_status;
pub mod task_runtime;

mod step_recorder;
