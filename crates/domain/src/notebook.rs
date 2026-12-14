//! Notebook domain types for investigative notebook entries and evidence citations.
//!
//! Provides types for structured note-taking during investigations: entries with
//! types like observations and findings, status tracking, and explicit citations
//! that link notebook content to graph nodes.

use serde::{Deserialize, Serialize};

/// The classification of a notebook entry, indicating the nature of the investigative note.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum EntryType {
    Observation,
    Hypothesis,
    Finding,
    ActionItem,
    Conclusion,
}

/// The review status of a notebook entry, tracking its maturity in the investigative workflow.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum EntryStatus {
    Draft,
    Reviewed,
    Final,
}

/// A single entry in the investigator's notebook, capturing structured notes and analysis.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NotebookEntry {
    /// Unique identifier for this notebook entry.
    pub id: String,
    /// The case this entry belongs to.
    pub case_id: String,
    /// Optional parent entry id for hierarchical threading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// Name of the investigator who authored this entry.
    pub author: String,
    /// The classification of this entry.
    pub entry_type: EntryType,
    /// Short title summarizing the entry.
    pub title: String,
    /// The full body of the entry in Markdown.
    pub body_markdown: String,
    /// Arbitrary tags attached to this entry.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The review status of this entry.
    pub status: EntryStatus,
    /// ISO 8601 creation timestamp.
    pub created_at: String,
    /// ISO 8601 last-updated timestamp.
    pub updated_at: String,
}

/// A citation linking a notebook entry to fixed evidence or a case-owned investigative target.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EvidenceCitation {
    /// Unique identifier for this citation.
    pub id: String,
    /// The notebook entry that this citation belongs to.
    pub entry_id: String,
    pub target: CitationTarget,
    /// Human-readable label for the citation link.
    pub display_label: String,
    /// Optional quoted snippet from the source that supports the citation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    /// ISO 8601 timestamp when this citation was created.
    pub cited_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "reference", rename_all = "snake_case")]
pub enum CitationTarget {
    Evidence(crate::evidence_lineage::EvidenceRef),
    Entity(String),
    Lead(String),
    NotebookEntry(String),
}

/// Cursor key for deterministic notebook/step pagination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotebookPageKey {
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

/// Filter criteria for listing notebook entries.
#[derive(Debug, Clone, Default)]
pub struct NotebookEntryFilters {
    pub entry_type: Option<EntryType>,
    pub status: Option<EntryStatus>,
    pub tags: Option<Vec<String>>,
    pub search: Option<String>,
    pub limit: Option<u32>,
    pub after: Option<NotebookPageKey>,
}

/// Filter criteria for listing investigation steps.
#[derive(Debug, Clone, Default)]
pub struct StepFilters {
    pub step_kind: Option<String>,
    pub success: Option<bool>,
    pub limit: Option<u32>,
    pub after: Option<NotebookPageKey>,
}
