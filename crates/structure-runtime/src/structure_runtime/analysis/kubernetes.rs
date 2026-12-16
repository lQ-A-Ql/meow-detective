use domain::{
    structure::{
        CancellationScope, CapabilityKind, ConflictReason, EvidenceRequirement, MetadataFailure,
        ResourceKind, SourceRevisionRef, TargetFailure,
    },
    DataSourceId,
};
use evidence_access::file_service::{FileServiceError, SourceReadContext};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use serde_json::{json, Value};

use source_reconstruction::cluster_service::{
    self, ClusterServiceError, KubernetesParsedArtifact, KubernetesParserError,
};

use crate::structure_runtime::{ExecutionContext, RuntimeError};

use super::{check_bytes, database_error, serialized_bytes};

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
    let inventory = cluster_service::discover_kubernetes_member_artifacts(&connection, &source_id)
        .map_err(cluster_error)?;
    inventory.require_complete().map_err(parser_error)?;
    if inventory.artifacts.is_empty() {
        return Err(RuntimeError::missing_capability(
            CapabilityKind::ResourceRecords,
        ));
    }
    context.check_active()?;
    let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
        &context.connection,
        context.case_root,
        source,
    )
    .map_err(|error| super::super::proof_state::classify(std::io::Error::other(error)))?;
    let mut reader =
        SourceReadContext::new_bound(&connection, &context.connection, context.case_root, scope)
            .map_err(file_error)?;
    let artifacts = parse_artifacts(context, &source_id, &mut reader, &inventory.artifacts)?;
    super::source::validate(context, source)?;
    context.check_active()?;
    let output = json!({
        "analysis": "kubernetes",
        "sourceRevision": source,
        "controlPlaneObserved": inventory.control_plane_observed,
        "inventory": {
            "scannedEntries": inventory.scanned_entries,
            "matchedEntries": inventory.matched_entries,
            "artifactCount": artifacts.len(),
            "complete": true,
        },
        "artifacts": artifacts,
        "diagnostics": [],
    });
    check_bytes(
        serialized_bytes(&output)?,
        context.request.resource_policy.page_bytes,
    )?;
    Ok(output)
}

fn parse_artifacts(
    context: &ExecutionContext<'_>,
    source_id: &DataSourceId,
    reader: &mut SourceReadContext<'_>,
    artifacts: &[cluster_service::KubernetesMemberArtifact],
) -> Result<Vec<Value>, RuntimeError> {
    let mut output = Vec::with_capacity(artifacts.len());
    let mut output_bytes = 0u64;
    for artifact in artifacts {
        if artifact.data_source_id != *source_id {
            return Err(RuntimeError::InvalidOutput);
        }
        let value = parse_artifact(context, reader, artifact)?;
        output_bytes = output_bytes
            .checked_add(serialized_bytes(&value)?)
            .ok_or(RuntimeError::Capacity)?;
        check_bytes(output_bytes, context.request.resource_policy.page_bytes)?;
        output.push(value);
    }
    Ok(output)
}

fn parse_artifact(
    context: &ExecutionContext<'_>,
    reader: &mut SourceReadContext<'_>,
    artifact: &cluster_service::KubernetesMemberArtifact,
) -> Result<Value, RuntimeError> {
    context.check_active()?;
    check_bytes(artifact.size, context.request.resource_policy.bytes)?;
    let (parsed, digest) =
        cluster_service::read_and_parse(reader, context.case_root, artifact, context.cancel)
            .map_err(cluster_error)?;
    let (status, evidence, diagnostics) = match parsed {
        Some(parsed) => ("parsed", evidence_json(parsed)?, Vec::<&str>::new()),
        None => ("candidate", Value::Null, vec!["parser_unavailable"]),
    };
    Ok(json!({
        "sourceId": artifact.data_source_id.0,
        "fileId": artifact.file_id.0,
        "path": artifact.path,
        "kind": artifact.kind.as_str(),
        "size": artifact.size,
        "deleted": artifact.deleted,
        "encrypted": artifact.encrypted,
        "sha256": digest,
        "status": status,
        "evidenceJson": evidence,
        "diagnostics": diagnostics,
    }))
}

fn evidence_json(parsed: KubernetesParsedArtifact) -> Result<Value, RuntimeError> {
    match parsed {
        KubernetesParsedArtifact::Kubeconfig(summary) => serde_json::to_value(summary),
        KubernetesParsedArtifact::StaticPodManifest(manifests) => {
            Ok(json!({ "manifests": manifests }))
        }
        KubernetesParsedArtifact::AuditLog(summary) => {
            if summary.invalid_lines != 0 || summary.truncated {
                return Err(RuntimeError::corrupt(if summary.truncated {
                    MetadataFailure::Truncated
                } else {
                    MetadataFailure::InvalidStructure
                }));
            }
            serde_json::to_value(summary)
        }
        KubernetesParsedArtifact::EtcdBackend(summary) => {
            if !summary.checksum_verified {
                return Err(RuntimeError::corrupt(MetadataFailure::InvalidChecksum));
            }
            serde_json::to_value(summary)
        }
        KubernetesParsedArtifact::EtcdWal(summary) => {
            if summary.checksum_failures != 0 {
                return Err(RuntimeError::corrupt(MetadataFailure::InvalidChecksum));
            }
            if summary.truncated_tail {
                return Err(RuntimeError::corrupt(MetadataFailure::Truncated));
            }
            serde_json::to_value(summary)
        }
        KubernetesParsedArtifact::CniNetwork(summary) => serde_json::to_value(summary),
    }
    .map_err(|_| RuntimeError::InvalidOutput)
}

fn cluster_error(error: ClusterServiceError) -> RuntimeError {
    match error {
        ClusterServiceError::KubernetesParser(error) => parser_error(error),
        ClusterServiceError::FileRead(error) => file_error(error),
        ClusterServiceError::Db(error) => database_error(error),
        ClusterServiceError::Io(error) => super::super::proof_state::classify(error),
        ClusterServiceError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
        ClusterServiceError::Unsupported => unsupported(),
        _ => RuntimeError::InvalidOutput,
    }
}

fn parser_error(error: KubernetesParserError) -> RuntimeError {
    match error {
        KubernetesParserError::Limit { kind, actual, max } => {
            let resource = match kind {
                "artifact bytes" | "audit bytes" | "audit line bytes" | "yaml bytes"
                | "etcd WAL bytes" | "etcd WAL payload" => ResourceKind::Bytes,
                _ => ResourceKind::ActiveWork,
            };
            RuntimeError::resource_limit(resource, actual as u64, max as u64)
        }
        KubernetesParserError::Truncated { .. } => {
            RuntimeError::corrupt(MetadataFailure::Truncated)
        }
        KubernetesParserError::Bolt(error) => {
            use evidence_access::bolt_reader_service::BoltReadError;
            match error {
                BoltReadError::Cancelled => RuntimeError::cancelled(CancellationScope::Target),
                BoltReadError::Timeout => RuntimeError::Target(TargetFailure::DeadlineExceeded),
                BoltReadError::Io(error) => super::super::proof_state::classify(error),
                BoltReadError::Decode => RuntimeError::corrupt(MetadataFailure::InvalidStructure),
                BoltReadError::InputChanged => {
                    RuntimeError::conflicted(ConflictReason::InputChanged)
                }
                BoltReadError::InputLimit
                | BoltReadError::OutputLimit
                | BoltReadError::EntryLimit
                | BoltReadError::DepthLimit => unsupported(),
                BoltReadError::InvalidInput => RuntimeError::InvalidDefinition,
                BoltReadError::Budget(source_kernel::resource_budget::ResourceError::Cancelled) => {
                    RuntimeError::cancelled(CancellationScope::Target)
                }
                BoltReadError::InvalidResponse | BoltReadError::Protocol(_) => {
                    RuntimeError::InvalidOutput
                }
                BoltReadError::MissingWorker
                | BoltReadError::WorkerFailed
                | BoltReadError::Budget(_) => RuntimeError::Target(TargetFailure::IoUnavailable),
            }
        }
        KubernetesParserError::WorkspaceRequired => RuntimeError::InvalidDefinition,
        _ => RuntimeError::corrupt(MetadataFailure::InvalidStructure),
    }
}

fn file_error(error: FileServiceError) -> RuntimeError {
    match error {
        FileServiceError::Db(error) => database_error(error),
        FileServiceError::Io(error) => super::super::proof_state::classify(error),
        FileServiceError::NotFound(_) => {
            RuntimeError::missing(EvidenceRequirement::ReferencedContent)
        }
        FileServiceError::Unsupported(_) => unsupported(),
        FileServiceError::Integrity(_) => RuntimeError::corrupt(MetadataFailure::InvalidChecksum),
        _ => RuntimeError::InvalidOutput,
    }
}

fn unsupported() -> RuntimeError {
    RuntimeError::unsupported(CapabilityKind::ResourceRecords)
}
