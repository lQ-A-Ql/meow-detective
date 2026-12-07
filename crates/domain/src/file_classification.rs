use crate::evidence_lineage::EvidenceRef;

#[derive(Debug, Clone)]
pub struct ClassifiedFile {
    pub file_id: String,
    pub evidence_ref: EvidenceRef,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub magic_type: Option<String>,
    pub classification_source: String,
}

#[derive(Debug, Clone)]
pub struct ClassificationSubcategory {
    pub name: String,
    pub file_count: u64,
    pub total_size: u64,
    pub files: Vec<ClassifiedFile>,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub struct ClassificationGroup {
    pub category: String,
    pub display_name: String,
    pub file_count: u64,
    pub total_size: u64,
    pub subcategories: Vec<ClassificationSubcategory>,
}

#[derive(Debug, Clone)]
pub struct FileClassificationBoard {
    pub status: String,
    pub generated_at: String,
    pub total_files: u64,
    pub total_size: u64,
    pub magic_classified_count: u64,
    pub metadata_classified_count: u64,
    pub groups: Vec<ClassificationGroup>,
    pub warnings: Vec<String>,
}
