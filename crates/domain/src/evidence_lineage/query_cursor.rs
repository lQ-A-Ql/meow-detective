use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::structure::canonical_identity_digest;

use super::query_budget::MAX_LINEAGE_PAGES;
use super::{
    validation, EvidenceLineageError, EvidenceRef, LineageQuery, LineageSnapshot,
    MAX_LINEAGE_DEPTH, MAX_LINEAGE_EDGES, MAX_LINEAGE_NODES,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "FrontierRecord")]
pub struct LineageFrontier {
    subject: EvidenceRef,
    depth: u16,
}

impl LineageFrontier {
    pub fn new(subject: EvidenceRef, depth: u16) -> Result<Self, EvidenceLineageError> {
        subject.validate()?;
        if !(1..=MAX_LINEAGE_DEPTH).contains(&depth) {
            return Err(EvidenceLineageError::InvalidCursorProgress);
        }
        Ok(Self { subject, depth })
    }

    pub fn subject(&self) -> &EvidenceRef {
        &self.subject
    }

    pub fn depth(&self) -> u16 {
        self.depth
    }
}

/// The digest detects inconsistent state; it grants no authority. The query
/// service must authorize the case and check that the pinned snapshot survives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "CursorRecord")]
pub struct LineageCursor {
    state_sha256: String,
    query_fingerprint: String,
    snapshot: LineageSnapshot,
    visited: Vec<EvidenceRef>,
    frontier: Vec<LineageFrontier>,
    edges_visited: u32,
    pages_emitted: u32,
}

impl LineageCursor {
    pub fn new(
        query: &LineageQuery,
        visited: Vec<EvidenceRef>,
        frontier: Vec<LineageFrontier>,
        edges_visited: u32,
        pages_emitted: u32,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self::from_record(CursorRecord {
            state_sha256: None,
            query_fingerprint: query.fingerprint()?,
            snapshot: query.snapshot().clone(),
            visited,
            frontier,
            edges_visited,
            pages_emitted,
        })?;
        value.validate_for(query)?;
        Ok(value)
    }

    pub fn query_fingerprint(&self) -> &str {
        &self.query_fingerprint
    }

    pub fn state_sha256(&self) -> &str {
        &self.state_sha256
    }

    pub fn snapshot(&self) -> &LineageSnapshot {
        &self.snapshot
    }

    pub fn visited(&self) -> &[EvidenceRef] {
        &self.visited
    }

    pub fn frontier(&self) -> &[LineageFrontier] {
        &self.frontier
    }

    pub fn edges_visited(&self) -> u32 {
        self.edges_visited
    }

    pub fn pages_emitted(&self) -> u32 {
        self.pages_emitted
    }

    pub fn validate_for(&self, query: &LineageQuery) -> Result<(), EvidenceLineageError> {
        self.validate_fields()?;
        if self.state_sha256 != self.canonical_state()? {
            return Err(EvidenceLineageError::IdentityMismatch);
        }
        if self.query_fingerprint != query.fingerprint()? || &self.snapshot != query.snapshot() {
            return Err(EvidenceLineageError::CursorBindingMismatch);
        }
        let budget = query.options().budget();
        if !self.visited.contains(query.subject())
            || self.visited.len() + self.frontier.len() > budget.max_nodes() as usize
            || self.edges_visited > budget.max_edges()
            || self.pages_emitted >= budget.max_pages()
            || self
                .frontier
                .iter()
                .any(|entry| entry.depth > budget.max_depth())
        {
            return Err(EvidenceLineageError::InvalidCursorProgress);
        }
        Ok(())
    }

    fn validate_fields(&self) -> Result<(), EvidenceLineageError> {
        validation::digest(&self.query_fingerprint, "query_fingerprint")?;
        self.snapshot.validate()?;
        validation::bounded(self.visited.len(), MAX_LINEAGE_NODES as usize, "visited")?;
        validation::bounded(self.frontier.len(), MAX_LINEAGE_NODES as usize, "frontier")?;
        if self.edges_visited > MAX_LINEAGE_EDGES
            || !(1..MAX_LINEAGE_PAGES).contains(&self.pages_emitted)
            || self.visited.len() + self.frontier.len() > MAX_LINEAGE_NODES as usize
            || self.visited.len() + self.frontier.len() > self.edges_visited as usize + 1
        {
            return Err(EvidenceLineageError::InvalidCursorProgress);
        }
        let mut identities = BTreeSet::new();
        for subject in &self.visited {
            validation::same_case(self.snapshot.case_id(), subject.case_id())?;
            if !identities.insert(subject.canonical_id()?) {
                return Err(EvidenceLineageError::Duplicate { field: "visited" });
            }
        }
        for entry in &self.frontier {
            validation::same_case(self.snapshot.case_id(), entry.subject.case_id())?;
            if !(1..=MAX_LINEAGE_DEPTH).contains(&entry.depth)
                || !identities.insert(entry.subject.canonical_id()?)
            {
                return Err(EvidenceLineageError::InvalidCursorProgress);
            }
        }
        Ok(())
    }

    fn canonical_state(&self) -> Result<String, EvidenceLineageError> {
        Ok(canonical_identity_digest(
            "evidence-lineage-cursor-v1",
            &(
                &self.query_fingerprint,
                &self.snapshot,
                &self.visited,
                &self.frontier,
                self.edges_visited,
                self.pages_emitted,
            ),
        )?)
    }

    fn from_record(record: CursorRecord) -> Result<Self, EvidenceLineageError> {
        let mut value = Self {
            state_sha256: String::new(),
            query_fingerprint: record.query_fingerprint,
            snapshot: record.snapshot,
            visited: validation::canonical_set(
                record.visited,
                MAX_LINEAGE_NODES as usize,
                "visited",
            )?,
            frontier: validation::canonical_set(
                record.frontier,
                MAX_LINEAGE_NODES as usize,
                "frontier",
            )?,
            edges_visited: record.edges_visited,
            pages_emitted: record.pages_emitted,
        };
        value.validate_fields()?;
        value.state_sha256 = value.canonical_state()?;
        if record
            .state_sha256
            .is_some_and(|expected| expected != value.state_sha256)
        {
            return Err(EvidenceLineageError::IdentityMismatch);
        }
        Ok(value)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FrontierRecord {
    subject: EvidenceRef,
    depth: u16,
}

impl TryFrom<FrontierRecord> for LineageFrontier {
    type Error = EvidenceLineageError;

    fn try_from(record: FrontierRecord) -> Result<Self, Self::Error> {
        Self::new(record.subject, record.depth)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CursorRecord {
    state_sha256: Option<String>,
    query_fingerprint: String,
    snapshot: LineageSnapshot,
    visited: Vec<EvidenceRef>,
    frontier: Vec<LineageFrontier>,
    edges_visited: u32,
    pages_emitted: u32,
}

impl TryFrom<CursorRecord> for LineageCursor {
    type Error = EvidenceLineageError;

    fn try_from(record: CursorRecord) -> Result<Self, Self::Error> {
        if record.state_sha256.is_none() {
            return Err(EvidenceLineageError::IdentityMismatch);
        }
        Self::from_record(record)
    }
}
