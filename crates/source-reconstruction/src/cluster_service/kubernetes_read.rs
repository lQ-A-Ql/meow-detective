use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

use evidence_access::bolt_reader_service::{BoltReadError, StagedBoltFile};
use evidence_access::file_service::RangeContentReader;
use source_kernel::resources::{ResourceError, Resources};

use super::{
    parse_kubernetes_artifact_in_workspace, KubernetesArtifactKind, KubernetesParsedArtifact,
    KubernetesParserError, Result,
};

const ETCD_BACKEND_LIMIT: u64 = 512 * 1024 * 1024;
const STANDARD_ARTIFACT_LIMIT: u64 = 16 * 1024 * 1024;
const ETCD_STREAM_CHUNK_BYTES: usize = 64 * 1024;

pub fn read_and_parse(
    context: &mut evidence_access::file_service::SourceReadContext<'_>,
    case_root: &std::path::Path,
    artifact: &super::KubernetesMemberArtifact,
    cancel: &AtomicBool,
) -> Result<(Option<KubernetesParsedArtifact>, String)> {
    if artifact.kind == KubernetesArtifactKind::EtcdBackend {
        return read_and_parse_etcd_backend(context, case_root, artifact, cancel);
    }
    if artifact.size > STANDARD_ARTIFACT_LIMIT {
        return Err(KubernetesParserError::Limit {
            kind: "artifact bytes",
            actual: artifact.size as usize,
            max: STANDARD_ARTIFACT_LIMIT as usize,
        }
        .into());
    }
    let bytes = evidence_access::file_service::read_file_bytes_for_case(
        context,
        &artifact.file_id,
        0,
        STANDARD_ARTIFACT_LIMIT as u32,
    )?;
    if bytes.len() as u64 != artifact.size {
        return Err(KubernetesParserError::Truncated {
            offset: bytes.len() as u64,
            context: "Kubernetes artifact",
        }
        .into());
    }
    let digest = infrastructure::hashing::sha256_bytes(&bytes);
    let parsed = parse_kubernetes_artifact_in_workspace(
        artifact.kind,
        &bytes,
        &case_root.join("derived/parser-inputs/bolt"),
        cancel,
    );
    ensure_not_cancelled(cancel)?;
    Ok((parsed?, digest))
}

/// Read non-sensitive identity metadata from kubelet flags or public certificates.
/// Private keys (`.key`) are never read.
pub fn read_identity_clues(
    context: &mut evidence_access::file_service::SourceReadContext<'_>,
    artifact: &super::KubernetesMemberArtifact,
    cancel: &AtomicBool,
) -> Result<(
    Option<super::kubernetes_identity::IdentityArtifactClue>,
    Option<String>,
)> {
    if !super::kubernetes_identity::is_identity_clue_candidate(artifact.kind, &artifact.path) {
        return Ok((None, None));
    }
    const IDENTITY_LIMIT: u64 = 1024 * 1024;
    if artifact.size > IDENTITY_LIMIT {
        return Err(KubernetesParserError::Limit {
            kind: "artifact bytes",
            actual: artifact.size as usize,
            max: IDENTITY_LIMIT as usize,
        }
        .into());
    }
    ensure_not_cancelled(cancel)?;
    let bytes = evidence_access::file_service::read_file_bytes_for_case(
        context,
        &artifact.file_id,
        0,
        IDENTITY_LIMIT as u32,
    )?;
    if bytes.len() as u64 != artifact.size {
        return Err(KubernetesParserError::Truncated {
            offset: bytes.len() as u64,
            context: "Kubernetes identity artifact",
        }
        .into());
    }
    let digest = infrastructure::hashing::sha256_bytes(&bytes);
    let clue =
        super::kubernetes_identity::parse_identity_artifact(artifact.kind, &artifact.path, &bytes)?;
    ensure_not_cancelled(cancel)?;
    Ok((clue, Some(digest)))
}

fn read_and_parse_etcd_backend(
    context: &mut evidence_access::file_service::SourceReadContext<'_>,
    case_root: &std::path::Path,
    artifact: &super::KubernetesMemberArtifact,
    cancel: &AtomicBool,
) -> Result<(Option<KubernetesParsedArtifact>, String)> {
    if artifact.size > ETCD_BACKEND_LIMIT {
        return Err(KubernetesParserError::Limit {
            kind: "artifact bytes",
            actual: artifact.size as usize,
            max: ETCD_BACKEND_LIMIT as usize,
        }
        .into());
    }
    let staged = {
        let _buffer_permit = source_kernel::resources::global_pool()
            .acquire_blocking(
                Resources {
                    bytes: ETCD_STREAM_CHUNK_BYTES as u64,
                    handles: 2,
                    ..Resources::default()
                },
                cancel,
            )
            .map_err(|error| match error {
                ResourceError::Cancelled => super::ClusterServiceError::Cancelled,
                other => super::ClusterServiceError::Io(other.into_io()),
            })?;
        stage_etcd_backend(context, case_root, artifact, cancel)?
    };
    let digest_hex = staged.input_sha256_hex();
    let summary = super::etcd_bolt::parse_etcd_bolt_metadata_from_staged_file(&staged, cancel)?;
    ensure_not_cancelled(cancel)?;
    Ok((
        Some(KubernetesParsedArtifact::EtcdBackend(summary)),
        digest_hex,
    ))
}

fn stage_etcd_backend(
    context: &mut evidence_access::file_service::SourceReadContext<'_>,
    case_root: &std::path::Path,
    artifact: &super::KubernetesMemberArtifact,
    cancel: &AtomicBool,
) -> Result<StagedBoltFile> {
    let workspace = case_root.join("derived/parser-inputs/bolt");
    let mut reader = context.open_file_range_by_id(&artifact.file_id)?;
    let stream: &mut dyn Read = match &mut reader {
        RangeContentReader::Seekable(inner) => inner,
        RangeContentReader::Streaming(inner) => inner,
    };
    let staged = StagedBoltFile::stage_from_reader(
        &workspace,
        stream,
        artifact.size,
        ETCD_BACKEND_LIMIT,
        cancel,
    )
    .map_err(|error| match error {
        BoltReadError::Cancelled => super::ClusterServiceError::Cancelled,
        BoltReadError::Io(io_err) if io_err.kind() == std::io::ErrorKind::UnexpectedEof => {
            KubernetesParserError::Truncated {
                offset: 0,
                context: "Kubernetes etcd backend",
            }
            .into()
        }
        other => KubernetesParserError::Bolt(other).into(),
    })?;
    Ok(staged)
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> Result<()> {
    if cancel_token.load(Ordering::Acquire) {
        Err(super::ClusterServiceError::Cancelled)
    } else {
        Ok(())
    }
}
