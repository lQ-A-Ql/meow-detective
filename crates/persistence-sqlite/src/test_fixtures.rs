//! Opt-in semantic fixtures for exercising persistence boundaries from downstream tests.
//!
//! Fixture operations preserve the opaque case-session boundary. SQL text and SQLite
//! connections remain private to the persistence owner.

use crate::{CaseWriteAccess, CaseWriteSession, DbResult};

pub(crate) mod app_services;
pub(crate) mod audit;
pub(crate) mod ceph_fs_lineage;
pub(crate) mod ceph_rbd_lineage;
pub(crate) mod concurrency;
pub(crate) mod desktop;
pub(crate) mod errors;
pub(crate) mod evidence;
pub(crate) mod import_pipeline;
mod import_recovery;
pub use import_recovery::{
    allow_job_completion, corrupt_run_outcome, reject_run_recovery_write,
    remove_run_output_checkpoint, run_job_binding_count, seed_execution_resume_request,
    RemovedRunCheckpoint, RunOutcomeFault, SavedRunOutcome,
};
pub(crate) mod lineage;
pub(crate) mod metadata;
pub(crate) mod provenance;
pub(crate) mod reconstruction;
pub(crate) mod runtime;
pub(crate) mod source_kernel;
pub(crate) mod structure;

pub use app_services::continuation::{
    is_commit_hook_constraint, nested_registration_counts, replace_nested_parent_on_begin,
    touch_nested_parent_on_commit,
};
pub use app_services::integration::case_state::{
    case_detail_table_presence, corrupt_first_investigation_step, drop_followup_projections,
    entity_resolution_counts, fail_data_source_delete_audit, latest_case_migration_count,
    prepare_catalog_recovery, released_artifact_reference_at, remove_latest_case_migration,
    replace_import_member_source, reset_catalog_phase, seed_legacy_global_file_table,
    set_catalog_publication_digest,
};
pub use app_services::integration::ceph::{
    cancel_catalog_preparation, delete_first_view_input, delete_view_attempt,
    fail_prepared_ready_update, fail_ready_state_update, first_ceph_scope_id,
    registered_cephfs_source_count,
};
pub use app_services::integration::evidence::{
    completed_evidence_task_count, content_index_entry_count, evidence_digest_count,
    evidence_task_count, evidence_task_state, exit_before_content_publication,
    published_content_generation, sealed_unpublished_content_generation,
};
pub use app_services::linux_e01::register_source;
pub use app_services::storage::{apply_catalog_fault, CatalogFault};
pub use app_services::structure::control::{
    activity_definition_count, before_selected_probe_open, case_activity_count,
    incomplete_processing_count, processing_outcomes, receipt_count, saved_receipt_bodies,
    set_confirmation_interrupted, set_source_platform as set_control_source_platform,
};
pub use app_services::structure::import::{
    authorized_import_counts, clear_timeline_output_observer, corrupt_manifest_handoff,
    exit_before_import_request_binding, import_set_count, import_set_outcome,
    import_source_operation_states, manifest_handoff_error, manifest_handoffs,
    observe_committed_timeline_output, open_read_only_import_cancellation_case,
    reject_job_completion, reject_manifest_status_write, reject_run_completion,
    single_imported_source, unpublished_input_counts, ManifestHandoffFault,
};
pub use app_services::structure::query::{
    assert_case_notes_write_rejected, corrupt_lineage_snapshot_anchor,
    insert_malformed_activity_definition, lineage_publication_counts, remove_run_event_storage,
};
pub use app_services::structure::revision_race::{
    clear_coordinator_observer, RevisionRaceHook, RevisionRacePoint,
};
pub use app_services::structure::topology::{
    artifact_present, assertion_version_id, execution_link_ids, lineage_ledger_binding,
    membership_provenance, publication_counts, timeline_links, verified_range_link_count,
    PublicationCounts,
};
pub use app_services::support::{
    cancelled_import_inventory, fail_import_set_member, first_import_set_id,
    reject_storage_publication, remove_derived_structure_attempt,
    reset_artifacts_capability_for_analysis_trial, single_import_run_state,
};
pub use app_services::timeline::mark_timeline_sources_ready_linux;
pub use app_services::unit::lifecycle::{
    case_reader_is_read_only, change_unrelated_ledger_schema, fail_publication_output,
    insert_publication_output, legacy_import_storage_counts, observe_ledger_page_work,
    on_publication_output_insert, plugin_registration_counts, prepare_publication_output,
    prepare_ready_publication_output, publication_output_count, publication_output_is_ready,
    ready_source, register_examined_case, reject_projection_confirmation, search_step_params,
    set_case_notes as set_lifecycle_case_notes, tamper_first_ledger_details,
};
pub use app_services::unit::report::{
    allow_analysis_confirmation, assertion_count, document_facts, exit_during_publication,
    generation_audit_count, observe_publication_work, observe_view_input_reads,
    publication_counts as report_publication_counts, reject_analysis_confirmation,
    reject_completion, report_facts, stop_observing_publication_work, write_chrome_history,
    ProcessExitPhase,
};
pub use audit::remove_required_ledger;
pub use ceph_fs_lineage::{remove_derived_source, seed_lineage_case};
pub use ceph_rbd_lineage::{
    insert_replacement_rbd_parent, remove_pending_rbd_replica, seed_rbd_lineage,
    set_pending_rbd_image_name,
};
pub use concurrency::{
    on_next_evidence_digest_read, on_next_source_revision_read, on_next_transaction_start,
};
pub use desktop::{
    application_file_entry_count, file_catalog_object_count,
    first_ceph_scope_id as desktop_first_ceph_scope_id, is_interrupt, linux_import_sets,
    read_only_case_rename_is_rejected, reader_query_only, run_interruptible_calculation,
    writer_policy, WriterPolicy,
};
pub use errors::{competing_writer_failure, operation_failure};
pub use evidence::explicit_digest_assertion_count;
pub use import_pipeline::{
    before_import_digest_write, delete_source_operations, storage_object_counts,
};
pub use lineage::{
    assertion_rows, begin_counting, checkpoint_reads, corrupt_ledger_details, corrupt_version_body,
    corrupt_version_relation, count, delete_snapshot_checkpoint, drop_ledger, finish_counting,
    reference_body_reads, set_projection_lease, source_revision_count, source_revision_json,
    stored_subject, stored_version, support_group_rows, support_link_rows,
    try_insert_unregistered_source_ref, try_replace_all_versions, try_replace_object_mapping,
    try_replace_version_body, LineageRows,
};
pub use metadata::{
    attempt_source_revision_content_update, attempt_storage_object_adapter_update,
    bitlocker_restore_intent_columns, bitlocker_restore_intent_count, clear_source_schema_version,
    delete_source_record, delete_structure_view_input, expire_processing_phase_lease,
    foreign_keys_enabled, insert_catalog_publication_source, insert_unchecked_structure_view_input,
    prepare_native_catalog_handoff, set_source_index_path, set_source_kind, set_source_platform,
    source_capability_tables, structure_view_input_count,
};
pub use provenance::{
    analysis_link_count, assertion_version_count, insert_artifact_support_link, projection_count,
    projection_record, reject_digest_projection_writes,
};
pub use reconstruction::{
    corrupt_catalog_publication, is_missing_required_row_error, missing_required_row_error,
    registered_source_count, remove_first_view_input, remove_view_attempt,
    restore_prepared_catalog_publication, seed_published_catalog, set_import_state_failure,
    CatalogCorruption, ImportStateFailure,
};
pub use runtime::{
    activity_count, activity_state_event_sequence, after_activity_success, after_retired_target,
    assertion_versions, attempt_activity_target_size_change, before_collection_execution,
    canonical_fact_count, canonical_lineage_snapshot, case_notes, clear_assertion_insert_observer,
    clear_receipt_read_observer, completed_activity_count, conflict_storage_object,
    execution_link_count, exit_after_parent_commit, exit_before_projection_completion,
    exit_on_window_success, failed_investigation_count, failed_projection_code, graph_node_count,
    has_running_activity, interrupt_owner_after_receipt_insert, investigation_link_count,
    investigation_link_sources, is_commit_rejected, is_constraint_failure,
    namespace_checkpoint_target, native_content_assertion_ids, native_read_assertion_ids,
    observe_assertion_inserts, observe_commits, on_completed_receipt_read,
    remove_activity_checkpoint, remove_run_capability, run_activity_link_count,
    running_activity_receipt_counts, running_projection_id, running_projection_lease, runtime_rows,
    set_case_name, set_case_notes, set_runtime_fault, stored_activity_state,
    succeeded_activity_receipts, timeline_projection_states, with_active_case_transaction,
    CanonicalLineageSnapshot, RuntimeFault, RuntimeRows,
};
pub use source_kernel::{
    attach_case_scope_query_observer, create_scope_output_fixture, create_state_output_fixture,
    mark_state_output_failed, on_first_scope_output, record_scope_output,
    replace_registered_source_path, scope_outputs, state_output, CaseScopeQueryObserver,
    ScopeQueryReads,
};
pub use structure::activity::{
    assert_activity_control_schema, assert_activity_identity_and_transition_triggers,
    assert_activity_rejects_input_references, assert_intake_authorization_is_immutable,
    assert_namespace_checkpoint_control_schema, assert_namespace_checkpoint_identity_triggers,
    assert_namespace_checkpoint_ordinal_blob_storage,
    assert_namespace_checkpoint_rejects_eof_restart, assert_observation_publication_is_immutable,
    assert_terminal_activity_rejects_restart, configure_intake_claim_contention,
    is_foreign_key_constraint,
};
pub use structure::bootstrap::target_result_count;
pub use structure::control::{
    control_history_count, delete_control_history, delete_owned_cancellations,
    retry_admission_counts, rewrite_retry_scope_as_run, run_cancellation_count, ControlHistory,
};
pub use structure::legacy::{
    apply_import_set_run_state_projection, delete_projection_import_set,
    delete_projection_registered_source, foreign_key_violation_count,
    import_set_projection_metadata, install_legacy_import_set_projection,
    install_legacy_lineage_roundtrip_schema, install_unchecked_nested_lineage_schema,
    negative_nested_range_conversion_column, prepare_nested_copy_source_migration,
    run_remaining_case_migrations, seed_negative_nested_range,
};
pub use structure::processing::{
    delete_processing_phase_source,
    expire_processing_phase_lease as structure_expire_processing_phase_lease,
    insert_default_processing_phase, insert_invalid_processing_phase, processing_phase_columns,
    processing_phase_row_count, processing_phase_state_index_exists, InvalidProcessingPhase,
};
pub use structure::receipt::{
    assert_bootstrap_history_empty_and_consistent,
    assert_receipt_mutations_rejected_with_recursive_triggers_disabled,
    assert_stored_run_input_mutations_rejected, delete_intake_after_recording,
    delete_run_inputs_without_case_deletion, insert_body_and_run_binding_without_validation,
    insert_exact_source_revision, insert_run_binding_without_validation, read_registered_run_count,
    sole_receipt_json, stored_receipt_counts,
};
pub use structure::run::{
    attempt_storage_corruption, capability_role_counts, case_run_event_count, delete_run_case,
    insert_import_job, measure_run_operations, registered_run_count, repeat_run_schema_migrations,
    run_schema_status, set_submission_busy_timeout,
    source_revision_count as run_source_revision_count, RunSchemaStatus, RunStorageCorruption,
};

/// Insert the minimal registered case row used by persistence contract fixtures.
pub fn insert_case(
    session: &(impl CaseWriteAccess + ?Sized),
    id: &str,
    name: &str,
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("INSERT INTO cases (id, name) VALUES (?1, ?2)", [id, name])?;
    Ok(())
}

/// Insert a registered source while retaining the schema defaults under test.
pub fn insert_source(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    id: &str,
    name: &str,
    kind: &str,
    source_path: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT INTO data_sources (id, case_id, name, kind, source_path)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![id, case_id, name, kind, source_path],
    )?;
    Ok(())
}

/// Cause binding inserts to fail so callers can verify task/binding atomicity.
pub fn set_mcp_binding_insert_failure(session: &CaseWriteSession, enabled: bool) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS temp.fail_mcp_binding_insert;")?;
    if enabled {
        conn.execute_batch(
            "CREATE TEMP TRIGGER fail_mcp_binding_insert
             BEFORE INSERT ON mcp_task_bindings
             BEGIN SELECT RAISE(ABORT, 'injected MCP binding failure'); END;",
        )?;
    }
    Ok(())
}

/// Terminate a child fixture process immediately before its MCP binding insert.
pub fn exit_before_mcp_binding(session: &CaseWriteSession, exit_code: i32) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_exit_before_mcp_binding",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i32> { std::process::exit(exit_code) },
    )?;
    conn.execute_batch(
        "CREATE TEMP TRIGGER fixture_exit_before_mcp_binding
         BEFORE INSERT ON mcp_task_bindings
         BEGIN SELECT fixture_exit_before_mcp_binding(); END;",
    )?;
    Ok(())
}
