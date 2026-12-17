//! Internal provenance records for case operations and import phase attempts.

use serde::{Deserialize, Serialize};

/// Cursor key for deterministic step pagination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepPageKey {
    pub timestamp: String,
    pub id: String,
}

/// A recorded investigation step for provenance tracking.
#[derive(Debug, Clone, PartialEq)]
pub struct InvestigationStep {
    pub id: String,
    pub case_id: String,
    pub step_kind: String,
    pub params_json: String,
    pub timestamp: String,
    pub duration_ms: Option<i64>,
    pub case_state_hash: Option<String>,
    pub success: Option<bool>,
    pub error_code: Option<String>,
}

/// Filter criteria for listing investigation steps.
#[derive(Debug, Clone, Default)]
pub struct StepFilters {
    pub step_kind: Option<String>,
    pub success: Option<bool>,
    pub limit: Option<u32>,
    pub after: Option<StepPageKey>,
}
