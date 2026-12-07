use serde::{Deserialize, Serialize};

/// Capability families tracked per data source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CapabilityKind {
    Catalog,
    Search,
    Timeline,
    Graph,
    PlatformFacts,
    Artifacts,
}

/// Lifecycle state of one per-source capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CapabilityState {
    Pending,
    Queued,
    Running,
    Ready,
    Partial,
    Deferred,
    Failed,
    Stale,
    Cancelled,
    NotApplicable,
}

#[derive(Debug, thiserror::Error)]
pub enum CapabilityValueError {
    #[error("unknown capability kind: {0}")]
    Kind(String),
    #[error("unknown capability state: {0}")]
    State(String),
}

impl CapabilityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::Search => "search",
            Self::Timeline => "timeline",
            Self::Graph => "graph",
            Self::PlatformFacts => "platformFacts",
            Self::Artifacts => "artifacts",
        }
    }

    pub fn from_storage_str(value: &str) -> Result<Self, CapabilityValueError> {
        match value {
            "catalog" => Ok(Self::Catalog),
            "search" => Ok(Self::Search),
            "timeline" => Ok(Self::Timeline),
            "graph" => Ok(Self::Graph),
            "platformFacts" => Ok(Self::PlatformFacts),
            "artifacts" => Ok(Self::Artifacts),
            _ => Err(CapabilityValueError::Kind(value.into())),
        }
    }
}

impl CapabilityState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Ready => "ready",
            Self::Partial => "partial",
            Self::Deferred => "deferred",
            Self::Failed => "failed",
            Self::Stale => "stale",
            Self::Cancelled => "cancelled",
            Self::NotApplicable => "notApplicable",
        }
    }

    pub fn from_storage_str(value: &str) -> Result<Self, CapabilityValueError> {
        match value {
            "pending" => Ok(Self::Pending),
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "ready" => Ok(Self::Ready),
            "partial" => Ok(Self::Partial),
            "deferred" => Ok(Self::Deferred),
            "failed" => Ok(Self::Failed),
            "stale" => Ok(Self::Stale),
            "cancelled" => Ok(Self::Cancelled),
            "notApplicable" => Ok(Self::NotApplicable),
            _ => Err(CapabilityValueError::State(value.into())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityProgress {
    pub done: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityAttempt {
    pub run_id: String,
    pub attempt_id: String,
    pub state: CapabilityState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<CapabilityProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCapability {
    pub data_source_id: String,
    pub capability: CapabilityKind,
    pub state: CapabilityState,
    pub revision: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<CapabilityProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// True = derived from markers at read time, not task-confirmed.
    pub derived: bool,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_attempt: Option<CapabilityAttempt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_receipt: Option<crate::evidence_lineage::ReceiptRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_sha256: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityMatrix {
    pub sources: Vec<SourceCapability>,
}
