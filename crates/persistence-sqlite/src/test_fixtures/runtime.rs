//! Typed observations and failure injection for structure runtime acceptance tests.

pub(crate) mod hooks;
pub(crate) mod observations;
pub(crate) mod recovery;

pub use hooks::{
    after_activity_success, after_retired_target, before_collection_execution,
    clear_assertion_insert_observer, clear_receipt_read_observer,
    interrupt_owner_after_receipt_insert, is_commit_rejected, is_constraint_failure,
    observe_assertion_inserts, observe_commits, on_completed_receipt_read, set_runtime_fault,
    RuntimeFault,
};
pub use observations::{
    activity_count, activity_state_event_sequence, assertion_versions, canonical_fact_count,
    canonical_lineage_snapshot, case_notes, completed_activity_count, execution_link_count,
    failed_investigation_count, failed_projection_code, graph_node_count, has_running_activity,
    investigation_link_count, investigation_link_sources, namespace_checkpoint_target,
    native_content_assertion_ids, native_read_assertion_ids, run_activity_link_count,
    running_activity_receipt_counts, running_projection_id, running_projection_lease, runtime_rows,
    set_case_name, set_case_notes, stored_activity_state, succeeded_activity_receipts,
    timeline_projection_states, CanonicalLineageSnapshot, RuntimeRows,
};
pub use recovery::{
    attempt_activity_target_size_change, before_archive_registration, conflict_storage_object,
    exit_after_parent_commit, exit_before_projection_completion, exit_on_window_success,
    remove_activity_checkpoint, remove_run_capability, with_active_case_transaction,
};
