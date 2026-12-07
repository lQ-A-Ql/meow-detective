use crate::{evidence_lineage::EvidenceRef, structure::SourceRevisionRef};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DigestScope {
    ContainerFile,
    ContainerSet,
    LogicalDisk,
    Partition,
    File,
    DerivedEvidence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DigestAlgorithm {
    Md5,
    Sha1,
    Sha256,
    Sm3,
}

impl DigestAlgorithm {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Md5 => "md5",
            Self::Sha1 => "sha1",
            Self::Sha256 => "sha256",
            Self::Sm3 => "sm3",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DigestStatus {
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "target",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum DigestTarget {
    ContainerFile(SourceRevisionRef),
    ContainerSet(SourceRevisionRef),
    LogicalDisk(SourceRevisionRef),
    Partition {
        source_revision: SourceRevisionRef,
        partition_index: u32,
    },
    File(EvidenceRef),
    DerivedEvidence(SourceRevisionRef),
}

impl DigestTarget {
    pub fn scope(&self) -> DigestScope {
        match self {
            Self::ContainerFile(_) => DigestScope::ContainerFile,
            Self::ContainerSet(_) => DigestScope::ContainerSet,
            Self::LogicalDisk(_) => DigestScope::LogicalDisk,
            Self::Partition { .. } => DigestScope::Partition,
            Self::File(_) => DigestScope::File,
            Self::DerivedEvidence(_) => DigestScope::DerivedEvidence,
        }
    }

    pub fn source(&self) -> Option<&SourceRevisionRef> {
        match self {
            Self::ContainerFile(source)
            | Self::ContainerSet(source)
            | Self::LogicalDisk(source)
            | Self::DerivedEvidence(source)
            | Self::Partition {
                source_revision: source,
                ..
            } => Some(source),
            Self::File(file) => file.source(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CalculateEvidenceDigestRequest {
    pub target: DigestTarget,
    pub algorithm: DigestAlgorithm,
    pub force_recompute: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceDigest {
    pub scope: DigestScope,
    pub algorithm: DigestAlgorithm,
    pub value: String,
    pub byte_length: u64,
    pub status: DigestStatus,
}
