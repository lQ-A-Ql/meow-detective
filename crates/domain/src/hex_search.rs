use crate::evidence_lineage::{EvidenceKind, EvidenceRef};

pub const DEFAULT_HEX_SEARCH_MAX_MATCHES: u32 = 1_000;
pub const MAX_HEX_SEARCH_MATCHES: u32 = 5_000;
pub const MAX_HEX_SEARCH_PATTERN_BYTES: usize = 64;
pub const MAX_ASCII_SEARCH_PATTERN_BYTES: usize = 256;

#[derive(Debug, thiserror::Error)]
pub enum HexSearchError {
    #[error("file reference must identify a catalog file")]
    NotFile,
    #[error("search pattern is empty")]
    EmptyPattern,
    #[error("hex pattern must contain whole hexadecimal bytes")]
    InvalidHex,
    #[error("search pattern exceeds {0} bytes")]
    PatternTooLong(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexSearchMode {
    Hex,
    Ascii,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexSearchPhase {
    Queued,
    Running,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
}

impl HexSearchPhase {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed)
    }
}

#[derive(Debug, Clone)]
pub struct HexSearchRequest {
    pub file_ref: EvidenceRef,
    pub mode: HexSearchMode,
    pub pattern: String,
    pub max_matches: Option<u32>,
}

impl HexSearchRequest {
    pub fn normalized_pattern(&self) -> Result<Vec<u8>, HexSearchError> {
        if self.file_ref.kind() != EvidenceKind::File {
            return Err(HexSearchError::NotFile);
        }
        match self.mode {
            HexSearchMode::Hex => normalize_hex_pattern(&self.pattern),
            HexSearchMode::Ascii => {
                let bytes = self.pattern.as_bytes();
                if bytes.is_empty() {
                    return Err(HexSearchError::EmptyPattern);
                }
                if bytes.len() > MAX_ASCII_SEARCH_PATTERN_BYTES {
                    return Err(HexSearchError::PatternTooLong(
                        MAX_ASCII_SEARCH_PATTERN_BYTES,
                    ));
                }
                Ok(bytes.to_vec())
            }
        }
    }

    pub fn max_matches(&self) -> usize {
        self.max_matches
            .unwrap_or(DEFAULT_HEX_SEARCH_MAX_MATCHES)
            .clamp(1, MAX_HEX_SEARCH_MATCHES) as usize
    }
}

fn normalize_hex_pattern(pattern: &str) -> Result<Vec<u8>, HexSearchError> {
    let mut digits = String::with_capacity(pattern.len());
    let mut chars = pattern.chars().peekable();
    while let Some(current) = chars.next() {
        if current.is_ascii_whitespace() || current == ',' {
            continue;
        }
        if current == '0' && matches!(chars.peek(), Some('x' | 'X')) {
            chars.next();
            continue;
        }
        if !current.is_ascii_hexdigit() {
            return Err(HexSearchError::InvalidHex);
        }
        digits.push(current);
    }
    if digits.is_empty() {
        return Err(HexSearchError::EmptyPattern);
    }
    if !digits.len().is_multiple_of(2) {
        return Err(HexSearchError::InvalidHex);
    }
    if digits.len() / 2 > MAX_HEX_SEARCH_PATTERN_BYTES {
        return Err(HexSearchError::PatternTooLong(MAX_HEX_SEARCH_PATTERN_BYTES));
    }
    hex::decode(digits).map_err(|_| HexSearchError::InvalidHex)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexSearchStatus {
    pub task_id: String,
    pub file_id: String,
    pub phase: HexSearchPhase,
    pub scanned_bytes: u64,
    pub total_bytes: u64,
    pub matches: Vec<u64>,
    pub truncated: bool,
    pub error: Option<String>,
    pub file_ref: EvidenceRef,
}
