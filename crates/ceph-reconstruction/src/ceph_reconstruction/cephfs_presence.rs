use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::cephfs_presence_validation::assess_presence;

pub const FSMAP_PRESENCE_KEY: &str = "ceph.fsmap.presence.v1";
pub const MDSMAP_PRESENCE_KEY: &str = "ceph.mdsmap.presence.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CephFsPresenceState {
    Present,
    Absent,
    Indeterminate,
}

impl std::fmt::Display for CephFsPresenceState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Present => "present",
            Self::Absent => "absent",
            Self::Indeterminate => "indeterminate",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CephFsPresenceMapKind {
    Fsmap,
    Mdsmap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CephFsPresenceDiagnostic {
    NoSourceEvidence,
    SourceSetIncomplete {
        expected: usize,
        observed: usize,
    },
    SourceUnavailable {
        source_id: String,
        reason: String,
    },
    MissingSnapshot {
        source_id: String,
        map: CephFsPresenceMapKind,
    },
    MalformedSnapshot {
        source_id: String,
        map: CephFsPresenceMapKind,
        reason: String,
    },
    FreshnessUnproven {
        source_id: String,
        map: CephFsPresenceMapKind,
        reason: String,
    },
    SnapshotIdentityMismatch {
        source_id: String,
        map: CephFsPresenceMapKind,
        reason: String,
    },
    ConflictingClusterIdentity {
        source_id: String,
        expected: String,
        observed: String,
    },
    ConflictingMapEpoch {
        source_id: String,
        map: CephFsPresenceMapKind,
        expected: u64,
        observed: u64,
    },
    ConflictingFilesystemSet {
        source_id: String,
        map: CephFsPresenceMapKind,
        expected: Vec<u64>,
        observed: Vec<u64>,
    },
    FsmapMdsmapMismatch {
        source_id: String,
        reason: String,
    },
    MissingMdsBinding {
        filesystem_id: u64,
    },
    InvalidFilesystemBinding {
        filesystem_id: u64,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CephFsPresenceAssessment {
    pub state: CephFsPresenceState,
    pub source_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster_identity: Option<String>,
    pub filesystem_count: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filesystems: Vec<CephFsFilesystemPresenceRecord>,
    pub fsmap_epoch: Option<u64>,
    pub mdsmap_epoch: Option<u64>,
    pub diagnostics: Vec<CephFsPresenceDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CephFsPresenceEvidence {
    pub source_id: String,
    pub fsmap: Option<CephFsMapPresenceSnapshot>,
    pub mdsmap: Option<CephFsMdsMapPresenceSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fsmap_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mdsmap_error: Option<String>,
}

impl CephFsPresenceEvidence {
    pub fn new(
        source_id: impl Into<String>,
        fsmap: Option<CephFsMapPresenceSnapshot>,
        mdsmap: Option<CephFsMdsMapPresenceSnapshot>,
    ) -> Self {
        Self {
            source_id: source_id.into(),
            fsmap,
            mdsmap,
            fsmap_error: None,
            mdsmap_error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CephFsMapPresenceSnapshot {
    pub schema_version: u32,
    pub cluster_identity: String,
    pub source_identity: String,
    pub inventory_identity: String,
    pub epoch: u64,
    pub captured_at: String,
    pub filesystems: Vec<CephFsFilesystemPresenceRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CephFsMdsMapPresenceSnapshot {
    pub schema_version: u32,
    pub cluster_identity: String,
    pub source_identity: String,
    pub inventory_identity: String,
    pub fsmap_epoch: u64,
    pub epoch: u64,
    pub captured_at: String,
    pub filesystems: Vec<CephFsMdsFilesystemPresenceRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CephFsFilesystemPresenceRecord {
    pub filesystem_id: u64,
    pub metadata_pool_id: u64,
    pub data_pool_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CephFsMdsFilesystemPresenceRecord {
    pub filesystem_id: u64,
    pub rank_count: u32,
}

#[derive(Debug, Error)]
pub enum CephFsPresenceError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
}

impl domain::error::ServiceErrorCategory for CephFsPresenceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Cancelled => {
                    domain::error::ErrorCategory::Cancelled
                }
                persistence_sqlite::DbErrorCategory::Timeout => {
                    domain::error::ErrorCategory::Timeout
                }
                persistence_sqlite::DbErrorCategory::Io => domain::error::ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Internal => {
                    domain::error::ErrorCategory::Internal
                }
            },
        }
    }
}

pub fn assess_cephfs_presence(
    evidence: &[CephFsPresenceEvidence],
    expected_source_count: usize,
) -> CephFsPresenceAssessment {
    assess_presence(evidence, expected_source_count)
}
