mod registered_range_paging;
mod structure_analysis_inputs;
mod structure_layer_analysis;
mod structure_lineage_process_recovery;
mod structure_namespace_inventory_reuse;
mod structure_native_catalog_probe;
mod structure_native_physical_scope;
mod structure_pending_publication;
mod structure_runtime_batch_one;
mod structure_runtime_dag;
mod structure_runtime_derived_native;
mod structure_runtime_execution;
mod structure_runtime_failure_isolation;
mod structure_runtime_frontier;
mod structure_runtime_goal_requirements;
mod structure_runtime_native_catalog;
mod structure_runtime_native_ceph;
mod structure_runtime_native_discovery;
mod structure_runtime_native_processing;
mod structure_runtime_publication_race;
mod structure_runtime_review;
mod structure_runtime_target_control;
use crate as runtime_api;
use crate::structure_runtime as runtime;

#[path = "../support/analysis_page_visitor.rs"]
pub(crate) mod analysis_page_visitor;
#[path = "../support/analysis_page_results.rs"]
pub(crate) mod analysis_results;
#[path = "../support/capability_index_test_ext.rs"]
pub(crate) mod capability_index_test_ext;
#[path = "../support/native_catalog_runtime_execution.rs"]
mod catalog_execution;
#[path = "../support/native_catalog_runtime_fixture.rs"]
pub(crate) mod catalog_fixture;
#[path = "../support/native_catalog_runtime_input.rs"]
mod catalog_input;
#[path = "../support/native_catalog_runtime_namespace.rs"]
mod catalog_namespace;
#[path = "../support/native_catalog_runtime_observed.rs"]
mod catalog_observed;
#[path = "../support/native_catalog_runtime_query.rs"]
mod catalog_query;
#[path = "../support/native_catalog_runtime_registry.rs"]
mod catalog_registry;
#[path = "../support/native_catalog_runtime_state.rs"]
mod catalog_state;
#[path = "../support/native_discovery_fixture.rs"]
pub(crate) mod discovery_fixture;
#[path = "../support/core_runtime_fixture.rs"]
pub(crate) mod fixture;
#[path = "../support/structure_layer_fixture.rs"]
pub(crate) mod layers;
#[path = "../support/namespace_processing.rs"]
pub(crate) mod namespace_processing;
#[path = "../support/native_processing_runtime.rs"]
mod processing;
#[path = "../support/structure_runtime_run.rs"]
pub(crate) mod runs;
#[path = "../support/runtime_report_goals_test_ext.rs"]
pub(crate) mod runtime_report_goals_test_ext;
#[path = "../support/runtime_report_test_ext.rs"]
pub(crate) mod runtime_report_test_ext;
