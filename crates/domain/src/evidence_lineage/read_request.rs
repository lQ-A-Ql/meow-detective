use super::{EvidenceLineageError, EvidenceRef, LineageDirection, LineageRelationKind};

#[derive(Debug, Clone)]
pub struct LineageReadRequest {
    pub subject: EvidenceRef,
    pub direction: LineageDirection,
    pub relations: Vec<LineageRelationKind>,
    pub max_depth: u16,
    pub max_nodes: u32,
    pub max_edges: u32,
    pub page_size: u16,
    pub page_bytes: u32,
    pub include_execution: bool,
    pub cursor: Option<String>,
}

impl LineageReadRequest {
    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.subject.validate()?;
        if self.relations.len() > 8
            || self
                .relations
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != self.relations.len()
        {
            return Err(EvidenceLineageError::Duplicate { field: "relations" });
        }
        super::LineageBudget::new(
            self.max_depth,
            self.max_nodes,
            self.max_edges,
            4096,
            self.page_size,
        )?;
        if self.page_bytes == 0
            || self.page_bytes > 4 * 1024 * 1024
            || self.cursor.as_ref().is_some_and(|cursor| {
                cursor.is_empty()
                    || cursor.len() > 16 * 1024
                    || !cursor.bytes().all(|byte| byte.is_ascii_graphic())
            })
        {
            return Err(EvidenceLineageError::InvalidQueryBudget);
        }
        Ok(())
    }
}
