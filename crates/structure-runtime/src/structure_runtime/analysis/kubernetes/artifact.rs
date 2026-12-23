use domain::structure::SourceRevisionRef;
use evidence_access::file_service::SourceReadContext;
use serde_json::{json, Value};
use source_reconstruction::cluster_service::{
    self, ClusterServiceError, IdentityArtifactClue, KubernetesMemberArtifact,
    KubernetesParsedArtifact, KubernetesParserError,
};

use crate::structure_runtime::{analysis_pages::PageWriter, ExecutionContext, RuntimeError};

use super::super::check_bytes;
use super::errors::is_fatal_cluster_error;
use super::errors::{cluster_error, file_error};

const DETAIL_CHUNK_ITEMS: usize = 128;

#[derive(Default)]
pub(super) struct IdentityCollector {
    pub kubelet_hostname_overrides: Vec<String>,
    pub client_certificate_nodes: Vec<String>,
    pub kubeconfig_user_nodes: Vec<String>,
    pub etcd_node_names: Vec<String>,
    pub audit_node_names: Vec<String>,
    pub ca_fingerprints: Vec<String>,
    pub apiserver_endpoints: Vec<String>,
}

pub(super) struct ArtifactOutcome {
    pub value: Value,
    pub status: &'static str,
}

pub(super) fn process_artifact(
    context: &ExecutionContext<'_>,
    reader: &mut SourceReadContext<'_>,
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    identity: &mut IdentityCollector,
) -> Result<ArtifactOutcome, RuntimeError> {
    context.check_active()?;
    check_bytes(artifact.size, context.request.resource_policy.bytes)?;
    if cluster_service::is_identity_clue_candidate(artifact.kind, &artifact.path) {
        return process_identity_artifact(context, reader, writer, artifact, identity);
    }
    let (parsed, digest) = match cluster_service::read_and_parse(
        reader,
        context.case_root,
        artifact,
        context.cancel,
    ) {
        Ok(outcome) => outcome,
        Err(error) => {
            if is_fatal_cluster_error(&error) {
                return Err(cluster_error(error));
            }
            let diag = format!("parse_failed:{}", error_code(&error));
            return Ok(ArtifactOutcome {
                status: "failed",
                value: artifact_entry(artifact, None, "failed", None, vec![diag]),
            });
        }
    };
    let Some(parsed) = parsed else {
        return Ok(ArtifactOutcome {
            status: "candidate",
            value: artifact_entry(
                artifact,
                Some(digest),
                "candidate",
                None,
                vec!["parser_unavailable".to_string()],
            ),
        });
    };
    let (status, summary, diagnostics) =
        persist_parsed(context, writer, artifact, parsed, identity)?;
    Ok(ArtifactOutcome {
        status,
        value: artifact_entry(artifact, Some(digest), status, summary, diagnostics),
    })
}

fn process_identity_artifact(
    context: &ExecutionContext<'_>,
    reader: &mut SourceReadContext<'_>,
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    identity: &mut IdentityCollector,
) -> Result<ArtifactOutcome, RuntimeError> {
    let (clue, digest) =
        match cluster_service::read_identity_clues(reader, artifact, context.cancel) {
            Ok(outcome) => outcome,
            Err(error) => {
                if is_fatal_cluster_error(&error) {
                    return Err(cluster_error(error));
                }
                let diag = format!("identity_parse_failed:{}", error_code(&error));
                return Ok(ArtifactOutcome {
                    status: "failed",
                    value: artifact_entry(artifact, None, "failed", None, vec![diag]),
                });
            }
        };
    let Some(clue) = clue else {
        return Ok(ArtifactOutcome {
            status: "candidate",
            value: artifact_entry(
                artifact,
                digest,
                "candidate",
                None,
                vec!["metadata_only".to_string()],
            ),
        });
    };
    let summary = record_identity_clue(&clue, identity);
    writer.push(json!({
        "sourceId": artifact.data_source_id.0,
        "fileId": artifact.file_id.0,
        "path": artifact.path,
        "kind": artifact.kind.as_str(),
        "identityClue": clue,
    }))?;
    Ok(ArtifactOutcome {
        status: "parsed",
        value: artifact_entry(artifact, digest, "parsed", Some(summary), Vec::new()),
    })
}

fn record_identity_clue(clue: &IdentityArtifactClue, identity: &mut IdentityCollector) -> String {
    match clue {
        IdentityArtifactClue::KubeletFlags(flags) => {
            if let Some(host) = &flags.hostname_override {
                identity.kubelet_hostname_overrides.push(host.clone());
                format!("hostname-override={host}")
            } else {
                "kubelet flags parsed".to_string()
            }
        }
        IdentityArtifactClue::Certificate(cert) => {
            if cert.is_ca_hint {
                identity
                    .ca_fingerprints
                    .push(cert.sha256_fingerprint.clone());
            }
            if let Some(node) = &cert.node_name {
                identity.client_certificate_nodes.push(node.clone());
            }
            match &cert.subject_common_name {
                Some(cn) => format!("subject CN={cn}"),
                None => format!("sha256={}", &cert.sha256_fingerprint[..16]),
            }
        }
    }
}

fn persist_parsed(
    context: &ExecutionContext<'_>,
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    parsed: KubernetesParsedArtifact,
    identity: &mut IdentityCollector,
) -> Result<(&'static str, Option<String>, Vec<String>), RuntimeError> {
    match parsed {
        KubernetesParsedArtifact::Kubeconfig(summary) => {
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
            writer.push(detail_envelope(artifact, serde_json::to_value(summary)?))?;
            Ok(("parsed", Some(text), Vec::new()))
        }
        KubernetesParsedArtifact::StaticPodManifest(manifests) => {
            let names: Vec<String> = manifests.iter().filter_map(|m| m.name.clone()).collect();
            let text = if names.is_empty() {
                format!("manifests={}", manifests.len())
            } else {
                format!("manifests={}", names.join(","))
            };
            writer.push(detail_envelope(artifact, json!({ "manifests": manifests })))?;
            Ok(("parsed", Some(text), Vec::new()))
        }
        KubernetesParsedArtifact::CniNetwork(summary) => {
            let text = format!("plugins={}", summary.plugin_types.join(","));
            writer.push(detail_envelope(artifact, serde_json::to_value(summary)?))?;
            Ok(("parsed", Some(text), Vec::new()))
        }
        KubernetesParsedArtifact::AuditLog(summary) => {
            persist_audit_log(context, writer, artifact, summary, identity)
        }
        KubernetesParsedArtifact::EtcdBackend(summary) => {
            persist_etcd_backend(context, writer, artifact, summary, identity)
        }
        KubernetesParsedArtifact::EtcdWal(summary) => {
            persist_etcd_wal(context, writer, artifact, summary)
        }
    }
}

fn persist_audit_log(
    context: &ExecutionContext<'_>,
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
    let event_count = summary.events.len();
    write_chunked(context, writer, artifact, "auditEvents", &summary.events)?;
    let status = if diagnostics.is_empty() {
        "parsed"
    } else if event_count > 0 {
        "partial"
    } else {
        "failed"
    };
    Ok((
        status,
        Some(format!(
            "events={event_count} invalid_lines={}",
            summary.invalid_lines
        )),
        diagnostics,
    ))
}

fn persist_etcd_backend(
    context: &ExecutionContext<'_>,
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
    write_chunked(context, writer, artifact, "etcdEntries", &summary.entries)?;
    Ok(("parsed", Some(text), Vec::new()))
}

fn persist_etcd_wal(
    context: &ExecutionContext<'_>,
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
    let count = verified.len();
    write_chunked(context, writer, artifact, "walRecords", &verified)?;
    let status = if diagnostics.is_empty() {
        "parsed"
    } else if count > 0 {
        "partial"
    } else {
        "failed"
    };
    Ok((
        status,
        Some(format!("verified_records={count}")),
        diagnostics,
    ))
}

fn write_chunked<T: serde::Serialize>(
    context: &ExecutionContext<'_>,
    writer: &mut PageWriter<'_, '_>,
    artifact: &KubernetesMemberArtifact,
    item_kind: &str,
    items: &[T],
) -> Result<(), RuntimeError> {
    let limit = (context.request.resource_policy.page_bytes / 2).max(1024);
    let mut chunk = Vec::new();
    let mut chunk_bytes = 0u64;
    for item in items {
        let encoded = serde_json::to_value(item)?;
        let size = serde_json::to_vec(&encoded)?.len() as u64;
        if !chunk.is_empty() && (chunk.len() >= DETAIL_CHUNK_ITEMS || chunk_bytes + size > limit) {
            writer.push(detail_envelope(
                artifact,
                json!({ "kind": item_kind, "items": std::mem::take(&mut chunk) }),
            ))?;
            chunk_bytes = 0;
        }
        chunk_bytes += size;
        chunk.push(encoded);
    }
    if !chunk.is_empty() {
        writer.push(detail_envelope(
            artifact,
            json!({ "kind": item_kind, "items": chunk }),
        ))?;
    }
    Ok(())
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

fn artifact_entry(
    artifact: &KubernetesMemberArtifact,
    digest: Option<String>,
    status: &str,
    summary: Option<String>,
    diagnostics: Vec<String>,
) -> Value {
    json!({
        "sourceId": artifact.data_source_id.0,
        "fileId": artifact.file_id.0,
        "path": artifact.path,
        "kind": artifact.kind.as_str(),
        "size": artifact.size,
        "deleted": artifact.deleted,
        "encrypted": artifact.encrypted,
        "sha256": digest,
        "status": status,
        "summary": summary,
        "diagnostics": diagnostics,
    })
}

fn error_code(error: &ClusterServiceError) -> &'static str {
    match error {
        ClusterServiceError::KubernetesParser(KubernetesParserError::Truncated { .. }) => {
            "truncated"
        }
        ClusterServiceError::KubernetesParser(KubernetesParserError::InvalidAuditJson {
            ..
        }) => "invalid_audit_json",
        ClusterServiceError::KubernetesParser(KubernetesParserError::InvalidText) => "invalid_text",
        ClusterServiceError::KubernetesParser(KubernetesParserError::InvalidBinary { .. }) => {
            "invalid_binary"
        }
        ClusterServiceError::KubernetesParser(KubernetesParserError::Bolt(_)) => "bolt_decode",
        ClusterServiceError::KubernetesParser(KubernetesParserError::Limit { .. }) => {
            "artifact_limit"
        }
        _ => "parse_error",
    }
}

pub(super) fn open_reader<'a>(
    context: &'a ExecutionContext<'_>,
    control: &'a persistence_source::SourceReadSession,
    source: &SourceRevisionRef,
) -> Result<SourceReadContext<'a>, RuntimeError> {
    let scope = evidence_access::source_runtime::acquire_catalog_scope(
        &context.connection,
        context.case_root,
        source,
    )
    .map_err(|error| super::super::super::proof_state::classify(std::io::Error::other(error)))?;
    SourceReadContext::new_bound(control, &context.connection, context.case_root, scope)
        .map_err(file_error)
}
