use serde::{Deserialize, Serialize};

use super::EvidenceLineageError;

pub const MAX_LINEAGE_DEPTH: u16 = 64;
pub const MAX_LINEAGE_NODES: u32 = 4096;
pub const MAX_LINEAGE_EDGES: u32 = 16384;
pub const MAX_LINEAGE_PAGES: u32 = 4096;
pub const MAX_LINEAGE_PAGE_SIZE: u16 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "BudgetRecord")]
pub struct LineageBudget {
    max_depth: u16,
    max_nodes: u32,
    max_edges: u32,
    max_pages: u32,
    page_size: u16,
}

impl LineageBudget {
    pub fn new(
        max_depth: u16,
        max_nodes: u32,
        max_edges: u32,
        max_pages: u32,
        page_size: u16,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            max_depth,
            max_nodes,
            max_edges,
            max_pages,
            page_size,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn max_depth(self) -> u16 {
        self.max_depth
    }

    pub fn max_nodes(self) -> u32 {
        self.max_nodes
    }

    pub fn max_edges(self) -> u32 {
        self.max_edges
    }

    pub fn max_pages(self) -> u32 {
        self.max_pages
    }

    pub fn page_size(self) -> u16 {
        self.page_size
    }

    pub fn validate(self) -> Result<(), EvidenceLineageError> {
        if !(1..=MAX_LINEAGE_DEPTH).contains(&self.max_depth)
            || !(1..=MAX_LINEAGE_NODES).contains(&self.max_nodes)
            || !(1..=MAX_LINEAGE_EDGES).contains(&self.max_edges)
            || !(1..=MAX_LINEAGE_PAGES).contains(&self.max_pages)
            || !(1..=MAX_LINEAGE_PAGE_SIZE).contains(&self.page_size)
            || u32::from(self.page_size) > self.max_nodes
        {
            return Err(EvidenceLineageError::InvalidQueryBudget);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BudgetRecord {
    max_depth: u16,
    max_nodes: u32,
    max_edges: u32,
    max_pages: u32,
    page_size: u16,
}

impl TryFrom<BudgetRecord> for LineageBudget {
    type Error = EvidenceLineageError;

    fn try_from(record: BudgetRecord) -> Result<Self, Self::Error> {
        Self::new(
            record.max_depth,
            record.max_nodes,
            record.max_edges,
            record.max_pages,
            record.page_size,
        )
    }
}
