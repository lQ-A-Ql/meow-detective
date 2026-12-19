//! Storage, connection, and resource kernel shared by application services.
//!
//! This crate owns the business-neutral foundation of the application-service
//! layer: case connections, source ready-state routing,
//! process resource budgets and admission,
//! E01 reader plans and caching, source publication leases, scoped background
//! task execution, and the partition probe model. It must never depend on `app-services`.

pub(crate) mod active_case;
pub(crate) mod artifact_storage_service;
pub(crate) mod connection;
pub(crate) mod derived_source_catalog;
pub(crate) mod e01_reader_cache;
pub mod partition_probe;
pub(crate) mod performance;
pub(crate) mod processing_phase_service;
pub(crate) mod resource_budget;
pub mod resources;
pub(crate) mod runtime_resources;
pub mod source_db;
pub mod source_runtime;
pub mod storage;
pub(crate) mod storage_manifest;
pub(crate) mod structure_run_status;
pub mod task_runtime;

pub use e01_reader_cache::{
    clear_e01_reader_cache, clear_e01_reader_cache_for_case, open_e01_reader_cached,
};

mod step_recorder;
