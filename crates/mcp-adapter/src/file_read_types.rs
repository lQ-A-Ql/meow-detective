use domain::structure::{SourceBinding, SourceRevisionRef};

pub const MCP_FILE_READ_MAX_BYTES: u32 = 64 * 1024;

#[derive(Debug, Clone)]
pub enum McpFileReadTarget {
    FileRef(domain::evidence_lineage::EvidenceRef),
    HandleId(String),
}

#[derive(Debug, Clone, Copy)]
pub enum McpFileReadEncoding {
    Auto,
    Utf8,
    Base64,
}

#[derive(Debug, Clone)]
pub struct McpFileReadRequest {
    pub target: McpFileReadTarget,
    pub offset: u64,
    pub length: u32,
    pub encoding: McpFileReadEncoding,
    pub expected_session_binding: Option<SourceBinding>,
}

pub struct McpFileExtractionRequest {
    pub file_ref: domain::evidence_lineage::EvidenceRef,
    pub destination_path: Option<std::path::PathBuf>,
    pub relative_path: Option<String>,
    pub overwrite: bool,
}

#[derive(Debug)]
pub enum McpFileContent {
    Text(String),
    Bytes(Vec<u8>),
}

#[derive(Debug)]
pub struct McpFileChunk {
    pub file_id: String,
    pub handle_id: String,
    pub source_revision: SourceRevisionRef,
    pub size: u64,
    pub offset: u64,
    pub bytes_read: u32,
    pub next_offset: u64,
    pub eof: bool,
    pub content: McpFileContent,
    pub chunk_sha256: [u8; 32],
    pub binding: Option<SourceBinding>,
}
