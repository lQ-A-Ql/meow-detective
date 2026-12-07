use crate::structure::{
    BootstrapActivityDefinition, SnapshotAnalysisReceipt, StructureBootstrapResult,
    VerificationReceipt,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StructureReceiptBody {
    Range(VerificationReceipt),
    Snapshot(SnapshotAnalysisReceipt),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureReceipt {
    pub case_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub body: StructureReceiptBody,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInput {
    pub case_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub ticket_id: String,
    pub work_key: String,
    pub input_subject_id: String,
    pub definition: BootstrapActivityDefinition,
    pub result: StructureBootstrapResult,
}
