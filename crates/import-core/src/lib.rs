//! Import pipeline capability layer.
//!
//! Owns import planning, staging, enumeration, scheduling, checkpointing and
//! publication for evidence sources. It sits above
//! `evidence-access` and must never depend on `app-services` or Tauri.

pub mod catalog;
pub mod pipeline;
pub mod processing;
pub mod projections;

pub(crate) mod application_events;
pub(crate) mod bitlocker_catalog_service;

pub(crate) mod import_analysis;
pub(crate) mod import_group_gate;
mod import_pipeline;
mod import_scheduler;
pub(crate) mod native_catalog_service;
mod parallel_enum;
mod publication_error;
pub(crate) mod resume;
pub(crate) mod search_metadata_projection;
mod staging;

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;
