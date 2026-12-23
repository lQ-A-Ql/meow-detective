use serde_json::{json, Value};
use source_reconstruction::cluster_service::{
    self, KubernetesMemberArtifact, KubernetesParsedArtifact,
};

use crate::structure_runtime::{analysis_pages::PageWriter, RuntimeError};

use super::artifact::IdentityCollector;

const DETAIL_CHUNK_ITEMS: usize = 128;
const MAX_SUMMARY_CHARS: usize = 256;

pub(super) fn persist_parsed(
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    parsed: KubernetesParsedArtifact,
    identity: &mut IdentityCollector,
) -> Result<(&'static str, Option<String>, Vec<String>), RuntimeError> {
    match parsed {
        KubernetesParsedArtifact::Kubeconfig(summary) => {
            persist_kubeconfig(writer, artifact, summary, identity)
        }
        KubernetesParsedArtifact::StaticPodManifest(manifests) => {
            persist_static_pod_manifests(writer, artifact, manifests)
        }
        KubernetesParsedArtifact::CniNetwork(summary) => {
            let text = truncate_text(&format!("plugins={}", summary.plugin_types.join(",")));
            let envelope = detail_envelope(artifact, serde_json::to_value(summary)?);
            if !push_bounded_detail(writer, envelope)? {
                return Ok((
                    "failed",
                    Some(text),
                    vec!["detail_exceeds_page_budget".to_string()],
                ));
            }
            Ok(("parsed", Some(text), Vec::new()))
        }
        KubernetesParsedArtifact::AuditLog(summary) => {
            persist_audit_log(writer, artifact, summary, identity)
        }
        KubernetesParsedArtifact::EtcdBackend(summary) => {
            persist_etcd_backend(writer, artifact, summary, identity)
        }
        KubernetesParsedArtifact::EtcdWal(summary) => persist_etcd_wal(writer, artifact, summary),
    }
}

fn persist_kubeconfig(
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    summary: cluster_service::KubeconfigSummary,
    identity: &mut IdentityCollector,
) -> Result<(&'static str, Option<String>, Vec<String>), RuntimeError> {
    for cluster in &summary.clusters {
        if let Some(server) = &cluster.server {
            identity.apiserver_endpoints.push(server.clone());
        }
        if let Some(ca) = &cluster.certificate_authority_sha256 {
            identity.ca_fingerprints.push(ca.clone());
        }
    }
    for user in &summary.users {
        if let Some(node) = &user.client_certificate_node_name {
            identity.client_certificate_nodes.push(node.clone());
        }
        if let Some(name) = user
            .name
            .as_deref()
            .and_then(|n| n.strip_prefix("system:node:"))
        {
            identity.kubeconfig_user_nodes.push(name.to_string());
        }
    }
    let text = format!(
        "clusters={} contexts={}",
        summary.clusters.len(),
        summary.contexts.len()
    );
    let mut diagnostics = Vec::new();
    let mut written = 0usize;
    let mut skipped = 0usize;
    let header = detail_envelope(
        artifact,
        json!({
            "kind": "kubeconfigHeader",
            "apiVersion": summary.api_version,
            "currentContext": summary.current_context,
            "clusterCount": summary.clusters.len(),
            "contextCount": summary.contexts.len(),
            "userCount": summary.users.len(),
        }),
    );
    if push_bounded_detail(writer, header)? {
        written += 1;
    } else {
        skipped += 1;
    }
    let (w, s) = write_chunked(writer, artifact, "kubeconfigClusters", &summary.clusters)?;
    written += w;
    skipped += s;
    let (w, s) = write_chunked(writer, artifact, "kubeconfigContexts", &summary.contexts)?;
    written += w;
    skipped += s;
    let (w, s) = write_chunked(writer, artifact, "kubeconfigUsers", &summary.users)?;
    written += w;
    skipped += s;
    if skipped > 0 {
        diagnostics.push("detail_exceeds_page_budget".to_string());
    }
    let status = if skipped == 0 {
        "parsed"
    } else if written > 0 {
        "partial"
    } else {
        "failed"
    };
    Ok((status, Some(text), diagnostics))
}

fn persist_static_pod_manifests(
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    manifests: Vec<cluster_service::StaticPodManifestSummary>,
) -> Result<(&'static str, Option<String>, Vec<String>), RuntimeError> {
    let names: Vec<String> = manifests.iter().filter_map(|m| m.name.clone()).collect();
    let text = truncate_text(&if names.is_empty() {
        format!("manifests={}", manifests.len())
    } else {
        format!("manifests={}", names.join(","))
    });
    let (written, skipped) = write_chunked(writer, artifact, "manifests", &manifests)?;
    if skipped > 0 {
        let status = if written > 0 { "partial" } else { "failed" };
        return Ok((
            status,
            Some(text),
            vec!["detail_exceeds_page_budget".to_string()],
        ));
    }
    Ok(("parsed", Some(text), Vec::new()))
}

fn persist_audit_log(
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    summary: cluster_service::KubernetesAuditParseResult,
    identity: &mut IdentityCollector,
) -> Result<(&'static str, Option<String>, Vec<String>), RuntimeError> {
    let mut diagnostics = Vec::new();
    if summary.invalid_lines > 0 {
        diagnostics.push(format!("audit_invalid_lines:{}", summary.invalid_lines));
    }
    if summary.truncated {
        diagnostics.push("audit_truncated".to_string());
    }
    for event in &summary.events {
        if let Some(node) = event
            .resource_object
            .as_ref()
            .filter(|obj| obj.get("kind").and_then(Value::as_str) == Some("Node"))
            .and_then(|obj| obj.pointer("/metadata/name").and_then(Value::as_str))
        {
            identity.audit_node_names.push(node.to_string());
        } else if let Some(node) = event
            .username
            .as_deref()
            .and_then(|u| u.strip_prefix("system:node:"))
        {
            identity.audit_node_names.push(node.to_string());
        }
    }
    let (written, skipped) = write_chunked(writer, artifact, "auditEvents", &summary.events)?;
    if skipped > 0 {
        diagnostics.push("detail_exceeds_page_budget".to_string());
    }
    let status = if diagnostics.is_empty() {
        "parsed"
    } else if written > 0 {
        "partial"
    } else {
        "failed"
    };
    Ok((
        status,
        Some(format!(
            "events={written} invalid_lines={}",
            summary.invalid_lines
        )),
        diagnostics,
    ))
}

fn persist_etcd_backend(
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    summary: cluster_service::EtcdBoltSummary,
    identity: &mut IdentityCollector,
) -> Result<(&'static str, Option<String>, Vec<String>), RuntimeError> {
    if !summary.checksum_verified {
        return Ok((
            "failed",
            Some("checksum invalid".to_string()),
            vec!["etcd_bolt_checksum_invalid".to_string()],
        ));
    }
    for entry in &summary.entries {
        if let Some(name) = entry
            .key
            .strip_prefix("/registry/minions/")
            .or_else(|| entry.key.strip_prefix("/registry/nodes/"))
        {
            if !name.contains('/') && !name.is_empty() {
                identity.etcd_node_names.push(name.to_string());
            }
        }
    }
    let text = format!(
        "txid={} buckets={} keys={}",
        summary.txid, summary.bucket_count, summary.key_count
    );
    let (written, skipped) = write_chunked(writer, artifact, "etcdEntries", &summary.entries)?;
    if skipped > 0 {
        let status = if written > 0 { "partial" } else { "failed" };
        return Ok((
            status,
            Some(text),
            vec!["detail_exceeds_page_budget".to_string()],
        ));
    }
    Ok(("parsed", Some(text), Vec::new()))
}

fn persist_etcd_wal(
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    summary: cluster_service::EtcdWalSummary,
) -> Result<(&'static str, Option<String>, Vec<String>), RuntimeError> {
    let verified: Vec<_> = summary
        .records
        .into_iter()
        .take_while(|record| record.checksum_valid)
        .collect();
    let mut diagnostics = Vec::new();
    if summary.checksum_failures > 0 {
        diagnostics.push(format!(
            "etcd_wal_checksum_failures:{}",
            summary.checksum_failures
        ));
    }
    if summary.truncated_tail {
        diagnostics.push("etcd_wal_truncated_tail".to_string());
    }
    let (written, skipped) = write_chunked(writer, artifact, "walRecords", &verified)?;
    if skipped > 0 {
        diagnostics.push("detail_exceeds_page_budget".to_string());
    }
    let status = if diagnostics.is_empty() {
        "parsed"
    } else if written > 0 {
        "partial"
    } else {
        "failed"
    };
    Ok((
        status,
        Some(format!("verified_records={written}")),
        diagnostics,
    ))
}

pub(super) fn write_chunked<T: serde::Serialize>(
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    item_kind: &str,
    items: &[T],
) -> Result<(usize, usize), RuntimeError> {
    let empty_envelope_bytes = serde_json::to_vec(&detail_envelope(
        artifact,
        json!({ "kind": item_kind, "items": [] }),
    ))?
    .len() as u64;
    let mut chunk = Vec::new();
    let mut chunk_bytes = 0u64;
    let mut written = 0usize;
    let mut skipped = 0usize;
    for item in items {
        let encoded = serde_json::to_value(item)?;
        let size = serde_json::to_vec(&encoded)?.len() as u64;
        let mut record_budget = writer.max_record_bytes()?;
        if empty_envelope_bytes.saturating_add(size) > record_budget {
            skipped += 1;
            continue;
        }
        let sep = if chunk.is_empty() { 0 } else { 1 };
        let next_total = empty_envelope_bytes
            .saturating_add(chunk_bytes)
            .saturating_add(sep)
            .saturating_add(size);
        if !chunk.is_empty() && (chunk.len() >= DETAIL_CHUNK_ITEMS || next_total > record_budget) {
            let count = chunk.len();
            let envelope = detail_envelope(
                artifact,
                json!({ "kind": item_kind, "items": std::mem::take(&mut chunk) }),
            );
            writer.push(envelope)?;
            written += count;
            chunk_bytes = 0;
            record_budget = writer.max_record_bytes()?;
            if empty_envelope_bytes.saturating_add(size) > record_budget {
                skipped += 1;
                continue;
            }
        }
        let item_sep = if chunk.is_empty() { 0 } else { 1 };
        chunk_bytes = chunk_bytes.saturating_add(item_sep).saturating_add(size);
        chunk.push(encoded);
    }
    if !chunk.is_empty() {
        let count = chunk.len();
        let envelope = detail_envelope(artifact, json!({ "kind": item_kind, "items": chunk }));
        writer.push(envelope)?;
        written += count;
    }
    Ok((written, skipped))
}

pub(super) fn push_bounded_detail(
    writer: &mut PageWriter<'_, '_>,
    value: Value,
) -> Result<bool, RuntimeError> {
    if !writer.fits_single_record(&value)? {
        return Ok(false);
    }
    writer.push(value)?;
    Ok(true)
}

pub(super) fn truncate_text(text: &str) -> String {
    if text.chars().count() <= MAX_SUMMARY_CHARS {
        return text.to_string();
    }
    let mut out: String = text.chars().take(MAX_SUMMARY_CHARS - 3).collect();
    out.push_str("...");
    out
}

fn detail_envelope(artifact: &KubernetesMemberArtifact, payload: Value) -> Value {
    json!({
        "sourceId": artifact.data_source_id.0,
        "fileId": artifact.file_id.0,
        "path": artifact.path,
        "kind": artifact.kind.as_str(),
        "payload": payload,
    })
}
