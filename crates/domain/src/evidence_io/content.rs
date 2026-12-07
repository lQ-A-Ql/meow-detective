#[derive(Debug, Clone)]
pub struct TextPreview {
    pub content: String,
    pub encoding: String,
    pub is_truncated: bool,
    pub line_count: usize,
    pub is_binary: bool,
    pub language: Option<String>,
    pub hex_dump: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DocumentTable {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct DocumentSection {
    pub title: String,
    pub lines: Vec<String>,
    pub table: Option<DocumentTable>,
}

#[derive(Debug, Clone)]
pub struct DocumentPreview {
    pub kind: String,
    pub summary: String,
    pub sections: Vec<DocumentSection>,
    pub truncated: bool,
    pub warnings: Vec<String>,
}
