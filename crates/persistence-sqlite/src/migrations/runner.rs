use crate::connection::{DbError, DbResult};
use rusqlite::Connection;

pub(crate) const MIGRATIONS: &[(&str, &str)] = &[
    ("0001_cases", include_str!("scripts/0001_cases.sql")),
    (
        "0002_data_sources",
        include_str!("scripts/0002_data_sources.sql"),
    ),
    ("0006_jobs", include_str!("scripts/0006_jobs.sql")),
    ("0007_reports", include_str!("scripts/0007_reports.sql")),
    (
        "0010_job_partition_progress",
        include_str!("scripts/0010_job_partition_progress.sql"),
    ),
    (
        "0015_create_audit_log",
        include_str!("scripts/0015_create_audit_log.sql"),
    ),
    (
        "0016_add_cascade_delete",
        include_str!("scripts/0016_add_cascade_delete.sql"),
    ),
    (
        "0018_job_partial_counts",
        include_str!("scripts/0018_job_partial_counts.sql"),
    ),
    (
        "0019_data_source_provenance",
        include_str!("scripts/0019_data_source_provenance.sql"),
    ),
    ("0023_graph", include_str!("scripts/0023_graph.sql")),
    (
        "0024_notebook",
        concat!(
            include_str!("scripts/0024_notebook.sql"),
            include_str!("scripts/fragments/0024_investigation_steps.sql"),
        ),
    ),
    ("0025_batch", include_str!("scripts/0025_batch.sql")),
    (
        "0026_correlation_cache",
        include_str!("scripts/0026_correlation_cache.sql"),
    ),
    (
        "0027_entity_index",
        include_str!("scripts/0027_entity_index.sql"),
    ),
    (
        "0028_entity_merge",
        include_str!("scripts/0028_entity_merge.sql"),
    ),
    (
        "0029_entity_relationships",
        include_str!("scripts/0029_entity_relationships.sql"),
    ),
    (
        "0034_data_source_storage",
        include_str!("scripts/0034_data_source_storage.sql"),
    ),
    (
        "0036_graph_node_order_index",
        include_str!("scripts/0036_graph_node_order_index.sql"),
    ),
    (
        "0037_ceph_rbd_derived_sources",
        include_str!("scripts/0037_ceph_rbd_derived_sources.sql"),
    ),
    (
        "0038_data_source_processing_phases",
        include_str!("scripts/0038_data_source_processing_phases.sql"),
    ),
    (
        "0039_data_source_catalog_publications",
        include_str!("scripts/0039_data_source_catalog_publications.sql"),
    ),
    (
        "0043_bitlocker_restore_intents",
        include_str!("scripts/0043_bitlocker_restore_intents.sql"),
    ),
    (
        "0047_forensic_fingerprints",
        include_str!("scripts/0047_forensic_fingerprints.sql"),
    ),
    (
        "0048_forensic_ledger",
        include_str!("scripts/0048_forensic_ledger.sql"),
    ),
    (
        "0049_forensic_ledger_batches",
        include_str!("scripts/0049_forensic_ledger_batches.sql"),
    ),
    (
        "0050_ceph_rbd_policy_provenance",
        include_str!("scripts/0050_ceph_rbd_policy_provenance.sql"),
    ),
    (
        "0051_linux_topology_scopes",
        include_str!("scripts/0051_linux_topology_scopes.sql"),
    ),
    (
        "0052_linux_import_sets",
        include_str!("scripts/0052_linux_import_sets.sql"),
    ),
    (
        "0053_cephfs_scope_lineage",
        include_str!("scripts/0053_cephfs_scope_lineage.sql"),
    ),
    (
        "0054_storage_objects",
        include_str!("scripts/0054_storage_objects.sql"),
    ),
    (
        "0055_environment_objects",
        include_str!("scripts/0055_environment_objects.sql"),
    ),
    (
        "0056_provenance_assertions",
        include_str!("scripts/0056_provenance_assertions.sql"),
    ),
    (
        "0057_import_set_member_metadata_ready",
        include_str!("scripts/0057_import_set_member_metadata_ready.sql"),
    ),
    (
        "0058_infrastructure_network_facts",
        include_str!("scripts/0058_infrastructure_network_facts.sql"),
    ),
    (
        "0059_expand_infrastructure_network_fact_kinds",
        include_str!("scripts/0059_expand_infrastructure_network_fact_kinds.sql"),
    ),
    (
        "0060_kubernetes_analysis_runs",
        include_str!("scripts/0060_kubernetes_analysis_runs.sql"),
    ),
    (
        "0061_nested_evidence_lineage",
        include_str!("scripts/0061_nested_evidence_lineage.sql"),
    ),
    (
        "0062_nested_parent_file_identity",
        include_str!("scripts/0062_nested_parent_file_identity.sql"),
    ),
    (
        "0063_evidence_tasks",
        include_str!("scripts/0063_evidence_tasks.sql"),
    ),
    (
        "0065_mcp_task_bindings",
        include_str!("scripts/0065_mcp_task_bindings.sql"),
    ),
    (
        "0066_storage_control_plane",
        include_str!("scripts/0066_storage_control_plane.sql"),
    ),
    (
        "0067_storage_recovery_status",
        include_str!("scripts/0067_storage_recovery_status.sql"),
    ),
    (
        "0068_source_capability",
        include_str!("scripts/0068_source_capability.sql"),
    ),
    (
        "0069_nested_range_sources",
        include_str!("scripts/0069_nested_range_sources.sql"),
    ),
    (
        "0070_structured_reports",
        include_str!("scripts/0070_structured_reports.sql"),
    ),
    (
        "0071_source_revisions",
        include_str!("scripts/0071_source_revisions.sql"),
    ),
    (
        "0072_storage_object_versions",
        include_str!("scripts/0072_storage_object_versions.sql"),
    ),
    (
        "0073_structure_core_s01",
        include_str!("scripts/0073_structure_core_s01.sql"),
    ),
    (
        "0074_structure_view_attempts",
        include_str!("scripts/0074_structure_view_attempts.sql"),
    ),
    (
        "0075_structure_object_retirement",
        include_str!("scripts/0075_structure_object_retirement.sql"),
    ),
    (
        "0076_structure_activities",
        include_str!("scripts/0076_structure_activities.sql"),
    ),
    (
        "0077_retire_kubernetes_analysis_runs",
        include_str!("scripts/0077_retire_kubernetes_analysis_runs.sql"),
    ),
    (
        "0078_structure_namespace_checkpoints",
        include_str!("scripts/0078_structure_namespace_checkpoints.sql"),
    ),
    (
        "0079_nested_derivation_inputs",
        include_str!("scripts/0079_nested_derivation_inputs.sql"),
    ),
    (
        "0080_structure_runs",
        include_str!("scripts/0080_structure_runs.sql"),
    ),
    (
        "0081_structure_intakes",
        include_str!("scripts/0081_structure_intakes.sql"),
    ),
    (
        "0082_structure_receipts",
        include_str!("scripts/0082_structure_receipts.sql"),
    ),
    (
        "0083_evidence_lineage",
        include_str!("scripts/0083_evidence_lineage.sql"),
    ),
    (
        "0084_structure_run_inputs",
        include_str!("scripts/0084_structure_run_inputs.sql"),
    ),
    (
        "0085_structure_run_control",
        include_str!("scripts/0085_structure_run_control.sql"),
    ),
    (
        "0086_linux_import_set_run_state",
        include_str!("scripts/0086_linux_import_set_run_state.sql"),
    ),
    (
        "0087_structure_run_attempt_selection",
        include_str!("scripts/0087_structure_run_attempt_selection.sql"),
    ),
    (
        "0088_structure_run_capabilities",
        include_str!("scripts/0088_structure_run_capabilities.sql"),
    ),
    (
        "0089_structure_run_request_capacity",
        include_str!("scripts/0089_structure_run_request_capacity.sql"),
    ),
    (
        "0090_lineage_projection_execution",
        include_str!("scripts/0090_lineage_projection_execution.sql"),
    ),
    (
        "0091_lifecycle_integrity",
        include_str!("scripts/0091_lifecycle_integrity.sql"),
    ),
    (
        "0092_content_index_handoff",
        include_str!("scripts/0092_content_index_handoff.sql"),
    ),
    (
        "0093_capability_result_generation",
        include_str!("scripts/0093_capability_result_generation.sql"),
    ),
    (
        "0094_network_fact_evidence_reference",
        include_str!("scripts/0094_network_fact_evidence_reference.sql"),
    ),
    (
        "0095_notebook_protocol",
        concat!(
            include_str!("scripts/0095_notebook_protocol.sql"),
            include_str!("scripts/fragments/0095_investigation_step_paging.sql"),
        ),
    ),
    (
        "0096_evidence_task_input",
        include_str!("scripts/0096_evidence_task_input.sql"),
    ),
    (
        "0097_lineage_recovery_lookup",
        concat!(
            include_str!("scripts/0097_lineage_recovery_lookup.sql"),
            include_str!("scripts/0090_lineage_projection_execution.sql"),
        ),
    ),
    (
        "0098_structure_run_resume",
        include_str!("scripts/0098_structure_run_resume.sql"),
    ),
    (
        "0099_structure_run_recovery",
        include_str!("scripts/0099_structure_run_recovery.sql"),
    ),
    (
        "0100_preparation_failure_cancellation",
        include_str!("scripts/0100_preparation_failure_cancellation.sql"),
    ),
    (
        "0101_structure_result_regeneration",
        include_str!("scripts/0101_structure_result_regeneration.sql"),
    ),
    (
        "0102_retire_notebook_query_state",
        include_str!("scripts/0102_retire_notebook_query_state.sql"),
    ),
    (
        "0103_retire_write_only_projections",
        include_str!("scripts/0103_retire_write_only_projections.sql"),
    ),
    (
        "0104_lineage_archives",
        include_str!("scripts/0104_lineage_archives.sql"),
    ),
    (
        "0105_case_projection_publication",
        include_str!("scripts/0105_case_projection_publication.sql"),
    ),
    (
        "0106_lineage_reference_scalar_kind",
        include_str!("scripts/0106_lineage_reference_scalar_kind.sql"),
    ),
    (
        "0107_retire_unused_projection_tables",
        include_str!("scripts/0107_retire_unused_projection_tables.sql"),
    ),
    (
        "0108_retire_provenance_assertions",
        include_str!("scripts/0108_retire_provenance_assertions.sql"),
    ),
    (
        "0109_internal_blake3",
        include_str!("scripts/0109_internal_blake3.sql"),
    ),
    (
        "0110_storage_publications",
        include_str!("scripts/0110_storage_publications.sql"),
    ),
    (
        "0111_observation_receipts",
        include_str!("scripts/0111_observation_receipts.sql"),
    ),
    (
        "0112_storage_discovery",
        include_str!("scripts/0112_storage_discovery.sql"),
    ),
    (
        "0113_discovery_budget",
        include_str!("scripts/0113_discovery_budget.sql"),
    ),
    (
        "0114_topology_snapshots",
        include_str!("scripts/0114_topology_snapshots.sql"),
    ),
    (
        "0115_lvm_members",
        include_str!("scripts/0115_lvm_members.sql"),
    ),
];

pub(crate) use super::case_graph::run_all as run_case_graph_all;

pub const MIGRATION_COUNT: usize = MIGRATIONS.len();
pub use super::run_case::latest_version;
pub(crate) use super::run_case::{current_version, run_all, run_new_case};
pub use super::version::MigrationHistory;

pub(crate) fn run_migrations(conn: &Connection, migrations: &[(&str, &str)]) -> DbResult<u32> {
    let pending = conn.pending_migrations(migrations)?;
    if pending.is_empty() {
        return Ok(0);
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )?;

    let mut index = 0usize;
    while index < pending.len() {
        let (name, sql) = pending[index];
        if super::storage_rebuild::StorageRebuild::is_rebuild(name) {
            apply_rebuild_migration(conn, name, sql)?;
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < pending.len()
            && !super::storage_rebuild::StorageRebuild::is_rebuild(pending[end].0)
        {
            end += 1;
        }
        apply_migration_batch(conn, &pending[index..end])?;
        index = end;
    }
    Ok(pending.len() as u32)
}

fn apply_rebuild_migration(conn: &Connection, name: &str, sql: &str) -> DbResult<()> {
    let rebuild_storage = super::storage_rebuild::StorageRebuild::prepare(conn, name)?;
    // Wrap in a transaction for atomicity. If the script fails,
    // the transaction is rolled back and the migration can be retried.
    conn.execute_batch("BEGIN").map_err(|e| {
        DbError::Migration(format!("Failed to begin transaction for {}: {}", name, e))
    })?;
    let migration_result = conn.execute_batch(sql).map_err(DbError::from);
    match migration_result {
        Ok(()) => {
            rebuild_storage.validate()?;
            conn.execute("INSERT INTO schema_migrations (name) VALUES (?1)", [name])
                .map_err(|e| {
                    DbError::Migration(format!("Failed to record migration {}: {}", name, e))
                })?;
            conn.execute_batch("COMMIT")
                .map_err(|e| DbError::Migration(format!("Failed to commit {}: {}", name, e)))?;
            Ok(())
        }
        Err(e) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(DbError::Migration(format!(
                "Migration {} failed: {}",
                name, e
            )))
        }
    }
}

fn apply_migration_batch(conn: &Connection, batch: &[(&str, &str)]) -> DbResult<()> {
    let first = batch[0].0;
    conn.execute_batch("BEGIN").map_err(|e| {
        DbError::Migration(format!("Failed to begin transaction for {}: {}", first, e))
    })?;
    for &(name, sql) in batch {
        if let Err(e) = conn.execute_batch(sql).map_err(DbError::from) {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(DbError::Migration(format!(
                "Migration {} failed: {}",
                name, e
            )));
        }
        if let Err(e) = conn.execute("INSERT INTO schema_migrations (name) VALUES (?1)", [name]) {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(DbError::Migration(format!(
                "Failed to record migration {}: {}",
                name, e
            )));
        }
    }
    conn.execute_batch("COMMIT")
        .map_err(|e| DbError::Migration(format!("Failed to commit {}: {}", first, e)))?;
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/notebook_retirement.rs"]
mod tests;
