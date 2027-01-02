use structure_runtime as runtime_api;
use structure_runtime::structure_runtime as runtime;

#[path = "support/analysis_page_visitor.rs"]
mod analysis_page_visitor;
#[path = "support/analysis_page_results.rs"]
mod analysis_results;
#[path = "support/target_control_btrfs.rs"]
mod btrfs_fixture;
#[path = "support/native_catalog_runtime_fixture.rs"]
mod catalog_fixture;
#[path = "support/native_catalog_runtime_observed.rs"]
mod catalog_observed;
#[path = "support/native_discovery_fixture.rs"]
mod discovery_fixture;
#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_layer_fixture.rs"]
mod layers;
#[path = "support/native_lineage_query.rs"]
mod lineage_query;
#[path = "support/namespace_processing.rs"]
mod namespace_processing;
#[path = "support/structure_runtime_derived_fixture.rs"]
mod native;
#[path = "support/native_pool_rbd_fixture.rs"]
mod rbd_fixture;
#[path = "support/resource_admission_log.rs"]
mod resource_admission_log;
#[path = "support/structure_runtime_run.rs"]
mod runs;
#[path = "support/runtime_report_test_ext.rs"]
mod runtime_report_test_ext;
#[path = "support/sealed_native_trace.rs"]
mod sealed;
#[path = "support/native_operation_trace.rs"]
mod trace;

#[path = "native/archive_publication.rs"]
mod archive_publication;
#[path = "native/evidence_analysis_parent_lineage.rs"]
mod evidence_analysis_parent_lineage;
#[path = "native/evidence_timeline_parent_lineage.rs"]
mod evidence_timeline_parent_lineage;
#[path = "native/namespace_processing_identity.rs"]
mod namespace_processing_identity;
#[path = "native/structure_legacy_native_readers.rs"]
mod structure_legacy_native_readers;
#[path = "native/structure_lineage_projection_failure.rs"]
mod structure_lineage_projection_failure;
#[path = "native/structure_linux_analysis_pages.rs"]
mod structure_linux_analysis_pages;
#[path = "native/structure_namespace_file_verifier.rs"]
mod structure_namespace_file_verifier;
#[path = "native/structure_namespace_run.rs"]
mod structure_namespace_run;
#[path = "native/structure_namespace_run_review.rs"]
mod structure_namespace_run_review;
#[path = "native/structure_native_operation_trace.rs"]
mod structure_native_operation_trace;
#[path = "native/structure_native_pool_lineage.rs"]
mod structure_native_pool_lineage;
#[path = "native/structure_native_rbd_lineage.rs"]
mod structure_native_rbd_lineage;
#[path = "native/structure_native_recovery_lineage.rs"]
mod structure_native_recovery_lineage;
#[path = "native/structure_native_trace_persistence.rs"]
mod structure_native_trace_persistence;
#[path = "native/structure_receipt_shared_native.rs"]
mod structure_receipt_shared_native;
#[path = "native/structure_runtime_native_ceph_real.rs"]
mod structure_runtime_native_ceph_real;
#[path = "native/structure_runtime_native_collection_scope.rs"]
mod structure_runtime_native_collection_scope;
#[path = "native/structure_runtime_owner.rs"]
mod structure_runtime_owner;
#[path = "native/structure_runtime_persisted_recovery.rs"]
mod structure_runtime_persisted_recovery;
#[path = "native/structure_runtime_process_recovery.rs"]
mod structure_runtime_process_recovery;
#[path = "native/structure_runtime_source_activity.rs"]
mod structure_runtime_source_activity;
#[path = "native/structure_runtime_target_control_cancellation.rs"]
mod structure_runtime_target_control_cancellation;
#[path = "native/structure_runtime_target_control_execution.rs"]
mod structure_runtime_target_control_execution;
#[path = "native/structure_runtime_window.rs"]
mod structure_runtime_window;
#[path = "native/structure_selected_native_plan.rs"]
mod structure_selected_native_plan;
#[path = "native/structure_stage_a.rs"]
mod structure_stage_a;
