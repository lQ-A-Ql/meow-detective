use crate::structure::{SourceBinding, SourceRevisionRef};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContentIndexRequest {
    pub source_revision: SourceRevisionRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContentIndexSummary {
    pub indexed: u64,
    pub binary: u64,
    pub oversized: u64,
    pub unreadable: u64,
    pub unsupported_encoding: u64,
    pub not_applicable: u64,
    pub expected: u64,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentIndexCoverage {
    pub binding: SourceBinding,
    pub summary: ContentIndexSummary,
    pub stale: bool,
    pub input_fingerprint: Option<String>,
}
