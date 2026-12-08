use crate::{evidence_lineage::EvidenceRef, structure::SourceRevisionRef};
use serde::{Deserialize, Serialize};

pub const MAX_REGISTRY_PAGE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
pub struct RegistryPageSizing {
    pub hives_response_bytes: fn(&RegistryHivePage) -> Option<usize>,
    pub key_bytes: fn(&RegistryKeyMetadata) -> usize,
    pub keys_response_bytes: fn(&RegistrySubkeyPage, usize) -> usize,
    pub value_bytes: fn(&RegistryValueMetadata) -> usize,
    pub values_response_bytes: fn(&RegistryValuePage, usize) -> usize,
    pub hit_bytes: fn(&RegistrySearchHit) -> usize,
    pub search_response_bytes: fn(&RegistrySearchPage, usize) -> usize,
    pub diagnostic_bytes: fn(&RegistryBrowserDiagnostic) -> usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryHiveView {
    Base,
    Recovered,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryHiveReadState {
    Candidate,
    Readable,
    Locked,
    Unsupported,
    Corrupt,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryItemReadState {
    Readable,
    Deferred,
    Unsupported,
    Corrupt,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryOverlaySource {
    Base,
    Recovered,
    Merged,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryBrowserCoverageStatus {
    Complete,
    Partial,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryValueDecodeStatus {
    Decoded,
    RawOnly,
    Partial,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryRecoveryStatus {
    NotNeeded,
    Recovered,
    Partial,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryLogSlot {
    Log1,
    Log2,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryLogFormat {
    Hvle,
    Dirt,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RegistryLogStatus {
    Applied,
    NotNeeded,
    Stale,
    Invalid,
    Unavailable,
    Duplicate,
    NotSelected,
    Missing,
    Ambiguous,
    Locked,
    TooLarge,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryBrowserSource {
    pub case_id: String,
    pub data_source_id: String,
    pub file_id: String,
    pub source_revision: SourceRevisionRef,
    pub input_fingerprint: String,
    pub view: RegistryHiveView,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryBrowserCoverage {
    pub declared_count: u64,
    pub returned_count: u32,
    pub skipped_count: u32,
    pub status: RegistryBrowserCoverageStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryBrowserDiagnostic {
    pub code: String,
    pub recoverable: bool,
    pub item_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryHiveDescriptor {
    pub file_ref: EvidenceRef,
    pub file_id: String,
    pub data_source_id: String,
    pub name: String,
    pub evidence_path: String,
    pub byte_length: u64,
    pub read_state: RegistryHiveReadState,
    pub partition_index: Option<u32>,
    pub profile_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryHiveListRequest {
    pub source: SourceRevisionRef,
    pub limit: u32,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryHivePage {
    pub source_revision: SourceRevisionRef,
    pub input_fingerprint: String,
    pub hives: Vec<RegistryHiveDescriptor>,
    pub coverage: RegistryBrowserCoverage,
    pub diagnostics: Vec<RegistryBrowserDiagnostic>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryKeyMetadata {
    pub key_id: String,
    pub path: String,
    pub name: String,
    pub cell_offset: u32,
    pub subkey_count: u32,
    pub value_count: u32,
    pub read_state: RegistryItemReadState,
    pub overlay_source: RegistryOverlaySource,
    pub last_write_filetime: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryHiveOpenRequest {
    pub file_ref: EvidenceRef,
    pub view: RegistryHiveView,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryHiveCloseRequest {
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryKeyResolveRequest {
    pub session_id: String,
    pub key_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySubkeysRequest {
    pub session_id: String,
    pub key_id: String,
    pub limit: u32,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySubkeyPage {
    pub keys: Vec<RegistryKeyMetadata>,
    pub coverage: RegistryBrowserCoverage,
    pub diagnostics: Vec<RegistryBrowserDiagnostic>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryValueMetadata {
    pub value_id: String,
    pub name: String,
    pub type_code: u32,
    pub type_name: String,
    pub byte_length: u64,
    pub preview: String,
    pub cell_offset: u32,
    pub read_state: RegistryItemReadState,
    pub overlay_source: RegistryOverlaySource,
    pub data_overlay_source: RegistryOverlaySource,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryValuesRequest {
    pub session_id: String,
    pub key_id: String,
    pub limit: u32,
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryValuePage {
    pub values: Vec<RegistryValueMetadata>,
    pub coverage: RegistryBrowserCoverage,
    pub diagnostics: Vec<RegistryBrowserDiagnostic>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryValueRangeRequest {
    pub session_id: String,
    pub key_id: String,
    pub value_id: String,
    pub offset: u64,
    pub length: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryValueRange {
    pub value_id: String,
    pub offset: u64,
    pub total_length: u64,
    pub bytes: Vec<u8>,
    pub eof: bool,
    pub decode_status: RegistryValueDecodeStatus,
    pub overlay_source: RegistryOverlaySource,
    pub diagnostics: Vec<RegistryBrowserDiagnostic>,
    pub decoded_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySearchRequest {
    pub session_id: String,
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySearchHit {
    pub kind: String,
    pub path: String,
    pub name: String,
    pub cell_offset: u32,
    pub matched_field: String,
    pub preview: String,
    pub key_cell_offset: u32,
    pub value_index: Option<u32>,
    pub data_offset: Option<u64>,
    pub overlay_source: RegistryOverlaySource,
    pub data_overlay_source: RegistryOverlaySource,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySearchPage {
    pub hits: Vec<RegistrySearchHit>,
    pub scanned_keys: u32,
    pub scanned_values: u32,
    pub skipped_count: u32,
    pub truncated: bool,
    pub total_matches: u64,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySearchLocateRequest {
    pub session_id: String,
    pub key_path: String,
    pub key_cell_offset: u32,
    pub value_cell_offset: Option<u32>,
    pub value_index: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistrySearchLocation {
    pub key: RegistryKeyMetadata,
    pub value: Option<RegistryValueMetadata>,
    pub values_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryLogProvenance {
    pub slot: RegistryLogSlot,
    pub status: RegistryLogStatus,
    pub applied_entries: u32,
    pub applied_pages: u32,
    pub file_id: Option<String>,
    pub evidence_path: Option<String>,
    pub byte_length: Option<u64>,
    pub sha256: Option<String>,
    pub format: Option<RegistryLogFormat>,
    pub first_sequence: Option<u32>,
    pub last_sequence: Option<u32>,
    pub diagnostic_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryRecovery {
    pub status: RegistryRecoveryStatus,
    pub base_sha256: Option<String>,
    pub base_primary_sequence: u32,
    pub base_secondary_sequence: u32,
    pub base_checksum_valid: bool,
    pub applied_entries: u32,
    pub applied_pages: u32,
    pub logs: Vec<RegistryLogProvenance>,
    pub diagnostic_codes: Vec<String>,
    pub result_sha256: Option<String>,
    pub result_sequence: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryHiveSession {
    pub file_ref: EvidenceRef,
    pub session_id: String,
    pub source: RegistryBrowserSource,
    pub hive: RegistryHiveDescriptor,
    pub root_key: RegistryKeyMetadata,
    pub expires_at: String,
    pub diagnostics: Vec<RegistryBrowserDiagnostic>,
    pub recovery: Option<RegistryRecovery>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryBrowserValue {
    pub name: String,
    pub value_type: String,
    pub decoded: String,
    pub raw_hex: String,
    pub cell_offset: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RegistryBrowserKey {
    pub overlay_source: RegistryOverlaySource,
    pub overlay_warning: Option<String>,
    pub path: String,
    pub name: String,
    pub cell_offset: u32,
    pub last_write_time: Option<u64>,
    pub subkey_count: u32,
    pub value_count: u32,
    pub values: Vec<RegistryBrowserValue>,
    pub subkeys: Vec<String>,
}
