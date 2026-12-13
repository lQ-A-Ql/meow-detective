use crate::{
    evidence_lineage::EvidenceRef,
    structure::{canonical_identity, CanonicalIdentityError},
};
use serde::{Deserialize, Serialize};

pub const REPORT_INPUT_PAGE_ROWS: usize = 128;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportArtifactWitness {
    pub artifact_id: String,
    pub source_object_id: Option<String>,
    pub record_sha256: String,
}

pub fn lineage_logical_key(
    subject: &EvidenceRef,
    predicate: &str,
    page: u64,
) -> Result<String, CanonicalIdentityError> {
    canonical_identity("report-lineage-v1", &(subject, predicate, page))
}
