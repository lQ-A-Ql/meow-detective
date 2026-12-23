mod artifact;
mod details;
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
    case_id: &str,
    source_id: &DataSourceId,
    generation_identity: &str,
) -> Result<bool, RuntimeError> {
    let inventory = cluster_service::discover_kubernetes_member_artifacts_for_generation(
        connection,
        case_id,
        source_id,
        generation_identity,
    )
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
        &source.case_id,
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
    let mut detail_writer = PageWriter::with_inputs(
        context,
        source,
        "kubernetes-artifact-details/1",
        input_capability_ids.clone(),
    )?;
    let mut summary_writer = PageWriter::with_inputs(
        context,
        source,
        "kubernetes-artifact-summaries/1",
        input_capability_ids.clone(),
    )?;
    let mut identity = IdentityCollector::default();
    let total_artifacts = inventory.artifacts.len() as u64;
    let inline_limit = (context.request.resource_policy.page_bytes / 4).min(16 * 1024);
    let mut inline_artifacts = Vec::new();
    let mut inline_bytes = 0u64;
    let (mut parsed_count, mut partial_count, mut failed_count) = (0u64, 0u64, 0u64);
    for entry in &inventory.artifacts {
        if entry.data_source_id != *source_id {
            return Err(RuntimeError::InvalidOutput);
        }
        let outcome = artifact::process_artifact(
            context,
            &mut reader,
            &mut detail_writer,
            entry,
            &mut identity,
        )?;
        let outcome = fit_artifact_summary(
            &summary_writer,
            entry,
            outcome,
            context.request.resource_policy.page_bytes,
        )?;
        match outcome.status {
            "parsed" => parsed_count += 1,
            "partial" => {
                parsed_count += 1;
                partial_count += 1;
            }
            "failed" => failed_count += 1,
            _ => {}
        }
        summary_writer.push(outcome.value.clone())?;
        if inline_artifacts.len() < MAX_INLINE_ARTIFACTS {
            let entry_bytes = serde_json::to_vec(&outcome.value)?.len() as u64 + 1;
            if inline_bytes.saturating_add(entry_bytes) <= inline_limit {
                inline_bytes += entry_bytes;
                inline_artifacts.push(outcome.value);
            }
        }
    }
    let detail_pages = detail_writer.finish()?;
    let artifact_pages = summary_writer.finish()?;
    if artifact_pages.record_count != total_artifacts {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(build_node_summary(
        source,
        inventory,
        identity,
        total_artifacts,
        parsed_count,
        partial_count,
        failed_count,
        artifact_pages,
        detail_pages,
        inline_artifacts,
    ))
}

fn fit_artifact_summary(
    summary_writer: &PageWriter<'_, '_>,
    entry: &cluster_service::KubernetesMemberArtifact,
    outcome: artifact::ArtifactOutcome,
    page_bytes: u64,
) -> Result<artifact::ArtifactOutcome, RuntimeError> {
    if summary_writer.fits_single_record(&outcome.value)? {
        return Ok(outcome);
    }
    let status = if outcome.status == "parsed" {
        "partial"
    } else {
        outcome.status
    };
    let sha256 = outcome.value.get("sha256").cloned().unwrap_or(Value::Null);
    let mut minimal = json!({
        "sourceId": entry.data_source_id.0,
        "fileId": entry.file_id.0,
        "path": entry.path,
        "kind": entry.kind.as_str(),
        "size": entry.size,
        "deleted": entry.deleted,
        "encrypted": entry.encrypted,
        "sha256": sha256,
        "status": status,
        "summary": Value::Null,
        "summaryTruncated": true,
        "diagnostics": ["summary_truncated_for_page_budget"],
    });
    if summary_writer.fits_single_record(&minimal)? {
        return Ok(artifact::ArtifactOutcome {
            status,
            value: minimal,
        });
    }
    minimal["pathTruncated"] = Value::Bool(true);
    minimal["path"] = Value::String(String::new());
    let skeleton_bytes = serde_json::to_vec(&minimal)?.len() as u64;
    if skeleton_bytes > summary_writer.max_record_bytes()? {
        return Err(RuntimeError::resource_limit(
            domain::structure::ResourceKind::Bytes,
            skeleton_bytes,
            page_bytes,
        ));
    }
    let boundaries: Vec<usize> = entry
        .path
        .char_indices()
        .map(|(idx, _)| idx)
        .chain(std::iter::once(entry.path.len()))
        .collect();
    let (mut lo, mut hi) = (0usize, boundaries.len().saturating_sub(1));
    let mut best = String::new();
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = if boundaries[mid] < entry.path.len() {
            format!("{}...", &entry.path[..boundaries[mid]])
        } else {
            entry.path.clone()
        };
        minimal["path"] = Value::String(candidate.clone());
        if summary_writer.fits_single_record(&minimal)? {
            best = candidate;
            lo = mid + 1;
        } else if mid == 0 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    minimal["path"] = Value::String(best);
    if !summary_writer.fits_single_record(&minimal)? {
        let required = serde_json::to_vec(&minimal)?.len() as u64;
        return Err(RuntimeError::resource_limit(
            domain::structure::ResourceKind::Bytes,
            required,
            page_bytes,
        ));
    }
    Ok(artifact::ArtifactOutcome {
        status,
        value: minimal,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_node_summary(
    source: &SourceRevisionRef,
    inventory: &cluster_service::KubernetesMemberArtifactInventory,
    identity: IdentityCollector,
    total_artifacts: u64,
    parsed_count: u64,
    partial_count: u64,
    failed_count: u64,
    artifact_pages: crate::structure_runtime::analysis_pages::AnalysisPageManifest,
    detail_pages: crate::structure_runtime::analysis_pages::AnalysisPageManifest,
    inline_artifacts: Vec<Value>,
) -> Value {
    let resolved = cluster_service::resolve_node_identity(&NodeIdentityInputs {
        kubelet_hostname_overrides: &identity.kubelet_hostname_overrides,
        client_certificate_nodes: &identity.client_certificate_nodes,
        kubeconfig_user_nodes: &identity.kubeconfig_user_nodes,
        etcd_node_names: &identity.etcd_node_names,
        audit_node_names: &identity.audit_node_names,
    });
    let status = node_status(total_artifacts, parsed_count, partial_count, failed_count);
    let mut diagnostics = resolved.diagnostics;
    if partial_count > 0 {
        diagnostics.push(format!("partial_artifacts:{partial_count}"));
    }
    if failed_count > 0 {
        diagnostics.push(format!("failed_artifacts:{failed_count}"));
    }
    let artifacts_truncated = (inline_artifacts.len() as u64) < total_artifacts;
    json!({
        "schemaVersion": 2,
        "analysis": "kubernetes",
        "sourceRevision": source,
        "status": status,
        "controlPlaneObserved": inventory.control_plane_observed,
        "nodeName": resolved.node_name,
        "nodeNameSource": resolved.source,
        "identityClues": {
            "caFingerprints": dedup_sorted_bounded(identity.ca_fingerprints, MAX_IDENTITY_CLUES),
            "apiserverEndpoints": dedup_sorted_bounded(identity.apiserver_endpoints, MAX_IDENTITY_CLUES),
        },
        "inventory": {
            "scannedEntries": inventory.scanned_entries,
            "matchedEntries": inventory.matched_entries,
            "artifactCount": total_artifacts,
            "parsedArtifactCount": parsed_count,
            "partialArtifactCount": partial_count,
            "failedArtifactCount": failed_count,
            "complete": true,
        },
        "artifactPages": artifact_pages,
        "artifactsTruncated": artifacts_truncated,
        "detailPages": detail_pages,
        "artifacts": inline_artifacts,
        "diagnostics": diagnostics,
    })
}

const MAX_INLINE_ARTIFACTS: usize = 32;
const MAX_IDENTITY_CLUES: usize = 64;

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

fn dedup_sorted_bounded(mut values: Vec<String>, cap: usize) -> Vec<String> {
    values.sort();
    values.dedup();
    values.truncate(cap);
    values
}

#[cfg(test)]
#[path = "../../../tests/unit/structure_kubernetes_budget.rs"]
mod tests;
