use crate::evidence_task::CarvedArtifact;

#[derive(Debug, Clone)]
pub struct CarvedRangeRequest {
    pub artifact_id: String,
    pub offset: u64,
    pub length: u32,
}

#[derive(Debug, Clone)]
pub struct CarvedRange {
    pub artifact_id: String,
    pub offset: u64,
    pub bytes: Vec<u8>,
    pub eof: bool,
}

#[derive(Debug, Clone)]
pub struct CarvedExportRequest {
    pub artifact_id: String,
    pub destination_path: String,
}

#[derive(Debug, Clone)]
pub struct CarvedExport {
    pub artifact_id: String,
    pub bytes_written: u64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct CarvedSearchRequest {
    pub data_source_id: String,
    pub query: String,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CarvedArtifactPage {
    pub items: Vec<CarvedArtifact>,
    pub next_cursor: Option<String>,
}
