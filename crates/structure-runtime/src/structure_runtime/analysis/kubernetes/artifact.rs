use domain::structure::SourceRevisionRef;
use evidence_access::file_service::SourceReadContext;
use serde_json::{json, Value};
use source_reconstruction::cluster_service::{
    self, ClusterServiceError, IdentityArtifactClue, KubernetesMemberArtifact,
    KubernetesParserError,
};

use crate::structure_runtime::{analysis_pages::PageWriter, ExecutionContext, RuntimeError};

use super::super::check_bytes;
use super::details::{persist_parsed, push_bounded_detail, truncate_text};
use super::errors::{cluster_error, file_error, is_fatal_cluster_error};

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
    let summary = truncate_text(&record_identity_clue(&clue, identity));
    let detail = json!({
        "sourceId": artifact.data_source_id.0,
        "fileId": artifact.file_id.0,
        "path": artifact.path,
        "kind": artifact.kind.as_str(),
        "identityClue": clue,
    });
    if !push_bounded_detail(writer, detail)? {
        return Ok(ArtifactOutcome {
            status: "failed",
            value: artifact_entry(
                artifact,
                digest,
                "failed",
                Some(summary),
                vec!["detail_exceeds_page_budget".to_string()],
            ),
        });
    }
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
            identity
                .ca_fingerprints
                .extend(cert.bundle_ca_fingerprints.iter().cloned());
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
