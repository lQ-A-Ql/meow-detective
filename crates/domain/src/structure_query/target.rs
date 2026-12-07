use crate::{evidence_lineage::EvidenceRef, structure::TargetResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureTarget {
    pub result: TargetResult,
    pub lineage_subjects: Vec<EvidenceRef>,
    pub source_lineage_subjects: Vec<EvidenceRef>,
}
