use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use evidence_access::file_service::RangeContentReader;
use sha2::{Digest, Sha256};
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
    let _buffer_permit = source_kernel::resources::global_pool()
        .try_acquire(
            Resources {
                bytes: ETCD_STREAM_CHUNK_BYTES as u64,
                handles: 2,
                ..Resources::default()
            },
            Some(cancel),
        )
        .map_err(|error| match error {
            ResourceError::Cancelled => super::ClusterServiceError::Cancelled,
            other => super::ClusterServiceError::Io(other.into_io()),
        })?;
    let (temp_path, total_read, digest_bytes) =
        stage_etcd_backend(context, case_root, artifact, cancel)?;
    let digest_hex = hex::encode(digest_bytes);
    let summary = super::etcd_bolt::parse_etcd_bolt_metadata_from_staged_file(
        temp_path.as_ref(),
        total_read,
        digest_bytes,
        cancel,
    )?;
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
) -> Result<(tempfile::TempPath, u64, [u8; 32])> {
    let workspace = case_root.join("derived/parser-inputs/bolt");
    std::fs::create_dir_all(&workspace)?;
    let mut staged = tempfile::NamedTempFile::new_in(&workspace)?;
    let mut reader = context.open_file_range_by_id(&artifact.file_id)?;
    let stream: &mut dyn Read = match &mut reader {
        RangeContentReader::Seekable(inner) => inner,
        RangeContentReader::Streaming(inner) => inner,
    };
    let mut buf = [0u8; ETCD_STREAM_CHUNK_BYTES];
    let mut hasher = Sha256::new();
    let mut total_read = 0u64;
    loop {
        ensure_not_cancelled(cancel)?;
        let count = stream.read(&mut buf)?;
        if count == 0 {
            break;
        }
        total_read = total_read
            .checked_add(count as u64)
            .ok_or(KubernetesParserError::Limit {
                kind: "artifact bytes",
                actual: usize::MAX,
                max: ETCD_BACKEND_LIMIT as usize,
            })?;
        if total_read > artifact.size {
            return Err(KubernetesParserError::Limit {
                kind: "artifact bytes",
                actual: total_read.min(usize::MAX as u64) as usize,
                max: artifact.size.min(usize::MAX as u64) as usize,
            }
            .into());
        }
        staged.write_all(&buf[..count])?;
        hasher.update(&buf[..count]);
    }
    drop(reader);
    if total_read != artifact.size {
        return Err(KubernetesParserError::Truncated {
            offset: total_read,
            context: "Kubernetes etcd backend",
        }
        .into());
    }
    staged.flush()?;
    let temp_path = staged.into_temp_path();
    Ok((temp_path, total_read, hasher.finalize().into()))
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> Result<()> {
    if cancel_token.load(Ordering::Acquire) {
        Err(super::ClusterServiceError::Cancelled)
    } else {
        Ok(())
    }
}
