use crate::evidence_lineage::EvidenceRef;

#[derive(Debug, Clone)]
pub struct FileTreeNode {
    pub id: String,
    pub name: String,
    pub depth: u32,
    pub has_children: bool,
    pub data_source_id: Option<String>,
    pub entry_type: Option<String>,
    pub size: Option<u64>,
    pub deleted: bool,
    pub hidden: bool,
    pub system: bool,
    pub encrypted: bool,
    pub node_type: Option<String>,
    pub status: Option<String>,
    pub expanded: Option<bool>,
    pub active: Option<bool>,
    pub evidence_ref: EvidenceRef,
}

#[derive(Debug, Clone)]
pub struct FileEntryRow {
    pub id: String,
    pub parent_id: Option<String>,
    pub path: String,
    pub name: String,
    pub entry_type: String,
    pub size: Option<u64>,
    pub ext: Option<String>,
    pub deleted: bool,
    pub hidden: bool,
    pub system: bool,
    pub read_only: bool,
    pub archive: bool,
    pub unix_mode: Option<u32>,
    pub encrypted: bool,
    pub created_at: Option<String>,
    pub modified_at: Option<String>,
    pub accessed_at: Option<String>,
    pub changed_at: Option<String>,
    pub hash_sha256: Option<String>,
    pub evidence_ref: EvidenceRef,
}

#[derive(Debug, Clone)]
pub struct FileChildrenPage {
    pub children: Vec<FileTreeNode>,
    pub total_count: u64,
    pub offset: u64,
    pub limit: u32,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub struct FileRowsPage {
    pub rows: Vec<FileEntryRow>,
    pub total_count: u64,
    pub offset: u64,
    pub limit: u32,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub struct FileJumpContext {
    pub target: FileEntryRow,
    pub directory: FileEntryRow,
    pub ancestor_directory_ids: Vec<String>,
    pub ancestor_nodes: Vec<FileTreeNode>,
    pub ancestors_complete: bool,
    pub row_offset: u64,
    pub requires_show_hidden: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileSortKey {
    #[default]
    Name,
    Size,
    ModifiedAt,
    Ext,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileSortDirection {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone)]
pub struct FileRowsRequest {
    pub parent_id: Option<String>,
    pub offset: u64,
    pub limit: u32,
    pub show_hidden: bool,
    pub sort_key: FileSortKey,
    pub sort_direction: FileSortDirection,
}

impl Default for FileRowsRequest {
    fn default() -> Self {
        Self {
            parent_id: None,
            offset: 0,
            limit: 500,
            show_hidden: false,
            sort_key: FileSortKey::Name,
            sort_direction: FileSortDirection::Asc,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileJumpRequest {
    pub file_ref: EvidenceRef,
    pub show_hidden: bool,
    pub page_limit: u32,
    pub sort_key: FileSortKey,
    pub sort_direction: FileSortDirection,
}

#[derive(Debug, Clone)]
pub struct FileDirectoryRowsRequest {
    pub directory_ref: EvidenceRef,
    pub options: FileRowsRequest,
}

#[derive(Debug, Clone)]
pub struct FileChildrenRequest {
    pub directory_ref: EvidenceRef,
    pub offset: u64,
    pub limit: u32,
    pub show_hidden: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FileTreeRequest {
    pub show_hidden: bool,
}

#[derive(Debug, Clone)]
pub struct FileExtractionRequest {
    pub operation_id: String,
    pub file_ref: EvidenceRef,
    pub destination_path: std::path::PathBuf,
    pub overwrite: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileExtractionResult {
    pub file_ref: crate::evidence_lineage::EvidenceRef,
    pub bytes_written: u64,
    pub source_size: Option<u64>,
    pub sha256: String,
    pub destination_file_name: String,
    pub size_verified: bool,
    pub audit_persisted: bool,
    pub warning: Option<String>,
}
