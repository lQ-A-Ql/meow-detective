mod artifact;
mod errors;

use std::collections::BTreeSet;

use domain::{
    structure::{CapabilityKind, EvidenceRequirement, SourceRevisionRef},
    DataSourceId,
};
use persistence_sqlite::repositories::DataSourceRepo;
use serde_json::{json, Value};
use source_reconstruction::cluster_service::{self, NodeIdentityInputs};

use crate::structure_runtime::{analysis_pages::PageWriter, ExecutionContext, RuntimeError};

use super::{check_bytes, database_error, serialized_bytes};
use artifact::IdentityCollector;
use errors::{cluster_error, parser_error};

pub(in crate::structure_runtime) fn seed_available(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    source_id: &DataSourceId,
) -> Result<bool, RuntimeError> {
    let inventory = cluster_service::discover_kubernetes_member_artifacts(connection, source_id)
        .map_err(cluster_error)?;
    Ok(!inventory.artifacts.is_empty())
}

pub(super) fn analyze(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    generation_identity: &str,
    input_capability_ids: &BTreeSet<String>,
) -> Result<Value, RuntimeError> {
    super::source::validate(context, source)?;
    context.check_active()?;
    let source_id = DataSourceId(source.source_id.clone());
    let storage = DataSourceRepo::new(&context.connection)
        .find_storage(&source_id)
        .map_err(database_error)?
        .ok_or_else(|| RuntimeError::missing(EvidenceRequirement::NamespacePage))?;
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(RuntimeError::missing(EvidenceRequirement::NamespacePage));
    }
    let connection = persistence_source::control::open_registered_source_db_read_only(
        &context.connection,
        context.case_root,
        &source_id,
    )
    .map_err(database_error)?;
    let inventory = cluster_service::discover_kubernetes_member_artifacts_for_generation(
        &connection,
        &source_id,
        generation_identity,
    )
    .map_err(cluster_error)?;
    inventory.require_complete().map_err(parser_error)?;
    if inventory.artifacts.is_empty() {
        return Err(RuntimeError::missing_capability(
            CapabilityKind::ResourceRecords,
        ));
    }
    context.check_active()?;
    let output = collect_node_output(
        context,
        source,
        &source_id,
        &connection,
        &inventory,
        input_capability_ids,
    )?;
    super::source::validate(context, source)?;
    context.check_active()?;
    check_bytes(
        serialized_bytes(&output)?,
        context.request.resource_policy.page_bytes,
    )?;
    Ok(output)
}

fn collect_node_output(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    source_id: &DataSourceId,
    connection: &persistence_source::SourceReadSession,
    inventory: &cluster_service::KubernetesMemberArtifactInventory,
    input_capability_ids: &BTreeSet<String>,
) -> Result<Value, RuntimeError> {
    let mut reader = artifact::open_reader(context, connection, source)?;
    let mut writer = PageWriter::with_inputs(
        context,
        source,
        "kubernetes-artifact-details/1",
        input_capability_ids.clone(),
    )?;
    let mut identity = IdentityCollector::default();
    let mut artifacts = Vec::with_capacity(inventory.artifacts.len());
    let (mut parsed_count, mut partial_count, mut failed_count) = (0u64, 0u64, 0u64);
    for entry in &inventory.artifacts {
        if entry.data_source_id != *source_id {
            return Err(RuntimeError::InvalidOutput);
        }
        let outcome =
            artifact::process_artifact(context, &mut reader, &mut writer, entry, &mut identity)?;
        match outcome.status {
            "parsed" => parsed_count += 1,
            "partial" => {
                parsed_count += 1;
                partial_count += 1;
            }
            "failed" => failed_count += 1,
            _ => {}
        }
        artifacts.push(outcome.value);
    }
    let detail_pages = writer.finish()?;
    let (node_name, node_name_source) = cluster_service::resolve_node_name(&NodeIdentityInputs {
        kubelet_hostname_overrides: &identity.kubelet_hostname_overrides,
        client_certificate_nodes: &identity.client_certificate_nodes,
        kubeconfig_user_nodes: &identity.kubeconfig_user_nodes,
        etcd_node_names: &identity.etcd_node_names,
        audit_node_names: &identity.audit_node_names,
    });
    let status = node_status(
        artifacts.len() as u64,
        parsed_count,
        partial_count,
        failed_count,
    );
    let mut diagnostics = Vec::new();
    if partial_count > 0 {
        diagnostics.push(format!("partial_artifacts:{partial_count}"));
    }
    if failed_count > 0 {
        diagnostics.push(format!("failed_artifacts:{failed_count}"));
    }
    Ok(json!({
        "schemaVersion": 2,
        "analysis": "kubernetes",
        "sourceRevision": source,
        "status": status,
        "controlPlaneObserved": inventory.control_plane_observed,
        "nodeName": node_name,
        "nodeNameSource": node_name_source,
        "identityClues": {
            "caFingerprints": dedup_sorted(identity.ca_fingerprints),
            "apiserverEndpoints": dedup_sorted(identity.apiserver_endpoints),
        },
        "inventory": {
            "scannedEntries": inventory.scanned_entries,
            "matchedEntries": inventory.matched_entries,
            "artifactCount": artifacts.len(),
            "parsedArtifactCount": parsed_count,
            "partialArtifactCount": partial_count,
            "failedArtifactCount": failed_count,
            "complete": true,
        },
        "detailPages": detail_pages,
        "artifacts": artifacts,
        "diagnostics": diagnostics,
    }))
}

fn node_status(total: u64, parsed: u64, partial: u64, failed: u64) -> &'static str {
    if total == 0 {
        "not_found"
    } else if partial > 0 || (parsed > 0 && failed > 0) {
        "partial"
    } else if failed > 0 && parsed == 0 {
        "failed"
    } else if parsed > 0 {
        "parsed"
    } else {
        "candidate"
    }
}

fn dedup_sorted(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values.dedup();
    values
}
