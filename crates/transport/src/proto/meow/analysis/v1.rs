// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CaseRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourceRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SourcePageRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceTime {
    #[prost(string, tag = "1")]
    pub text: ::prost::alloc::string::String,
    #[prost(sint64, optional, tag = "2")]
    pub unix_millis: ::core::option::Option<i64>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct Provenance {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub artifact_path: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub parser: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub parsed_at: ::core::option::Option<EvidenceTime>,
    #[prost(enumeration = "ParseStatus", tag = "5")]
    pub status: i32,
    #[prost(string, repeated, tag = "6")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FieldProvenance {
    #[prost(string, tag = "1")]
    pub field: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub value_name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub hive_path: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub parser: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct DiagnosticCounts {
    #[prost(uint64, tag = "1")]
    pub capability_limits: u64,
    #[prost(uint64, tag = "2")]
    pub corrupt_inputs: u64,
    #[prost(uint64, tag = "3")]
    pub read_failures: u64,
    #[prost(uint64, tag = "4")]
    pub recovered_inputs: u64,
    #[prost(uint64, tag = "5")]
    pub empty_inputs: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExtractionSectionRun {
    #[prost(string, tag = "1")]
    pub key: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub label: ::prost::alloc::string::String,
    #[prost(enumeration = "ParseStatus", tag = "3")]
    pub status: i32,
    #[prost(uint64, tag = "4")]
    pub scanned_count: u64,
    #[prost(uint64, tag = "5")]
    pub artifact_count: u64,
    #[prost(uint64, tag = "6")]
    pub timeline_event_count: u64,
    #[prost(string, repeated, tag = "7")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExtractionRun {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(uint64, tag = "2")]
    pub scanned_count: u64,
    #[prost(uint64, tag = "3")]
    pub checkpoint_hit_count: u64,
    #[prost(uint64, tag = "4")]
    pub artifact_count: u64,
    #[prost(uint64, tag = "5")]
    pub timeline_event_count: u64,
    #[prost(message, repeated, tag = "6")]
    pub sections: ::prost::alloc::vec::Vec<ExtractionSectionRun>,
    #[prost(message, optional, tag = "7")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "8")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub diagnostic_counts: ::core::option::Option<DiagnosticCounts>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ExtractionRunResponse {
    #[prost(oneof = "extraction_run_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<extraction_run_response::Result>,
}
/// Nested message and enum types in `ExtractionRunResponse`.
pub mod extraction_run_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ExtractionRun),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ParseStatus {
    Unspecified = 0,
    Parsed = 1,
    Partial = 2,
    NotParsed = 3,
    Unavailable = 4,
    CandidateFound = 5,
    NotFound = 6,
    Failed = 7,
}
impl ParseStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ParseStatus::Unspecified => "PARSE_STATUS_UNSPECIFIED",
            ParseStatus::Parsed => "PARSE_STATUS_PARSED",
            ParseStatus::Partial => "PARSE_STATUS_PARTIAL",
            ParseStatus::NotParsed => "PARSE_STATUS_NOT_PARSED",
            ParseStatus::Unavailable => "PARSE_STATUS_UNAVAILABLE",
            ParseStatus::CandidateFound => "PARSE_STATUS_CANDIDATE_FOUND",
            ParseStatus::NotFound => "PARSE_STATUS_NOT_FOUND",
            ParseStatus::Failed => "PARSE_STATUS_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "PARSE_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "PARSE_STATUS_PARSED" => Some(Self::Parsed),
            "PARSE_STATUS_PARTIAL" => Some(Self::Partial),
            "PARSE_STATUS_NOT_PARSED" => Some(Self::NotParsed),
            "PARSE_STATUS_UNAVAILABLE" => Some(Self::Unavailable),
            "PARSE_STATUS_CANDIDATE_FOUND" => Some(Self::CandidateFound),
            "PARSE_STATUS_NOT_FOUND" => Some(Self::NotFound),
            "PARSE_STATUS_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserHistorySummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(uint64, tag = "2")]
    pub visit_total: u64,
    #[prost(uint64, tag = "3")]
    pub download_total: u64,
    #[prost(uint64, tag = "4")]
    pub cookie_total: u64,
    #[prost(uint64, tag = "5")]
    pub session_total: u64,
    #[prost(uint64, tag = "6")]
    pub password_total: u64,
    #[prost(uint64, tag = "7")]
    pub extension_total: u64,
    #[prost(message, repeated, tag = "8")]
    pub visits: ::prost::alloc::vec::Vec<BrowserVisit>,
    #[prost(message, repeated, tag = "9")]
    pub downloads: ::prost::alloc::vec::Vec<BrowserDownload>,
    #[prost(message, repeated, tag = "10")]
    pub cookies: ::prost::alloc::vec::Vec<BrowserCookie>,
    #[prost(message, repeated, tag = "11")]
    pub sessions: ::prost::alloc::vec::Vec<BrowserSessionTab>,
    #[prost(message, repeated, tag = "12")]
    pub passwords: ::prost::alloc::vec::Vec<BrowserPassword>,
    #[prost(message, repeated, tag = "13")]
    pub extensions: ::prost::alloc::vec::Vec<BrowserExtension>,
    #[prost(message, optional, tag = "14")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "15")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserVisit {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub browser: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub profile: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub url: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub title: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "8")]
    pub visit_time: ::core::option::Option<EvidenceTime>,
    #[prost(uint64, tag = "9")]
    pub visit_count: u64,
    #[prost(string, optional, tag = "10")]
    pub record_kind: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub row_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub visit_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub raw_timestamp: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub raw_time_basis: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserDownload {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub browser: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub profile: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub source_profile: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub url: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub target_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "9")]
    pub start_time: ::core::option::Option<EvidenceTime>,
    #[prost(uint64, tag = "10")]
    pub total_bytes: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserCookie {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub browser: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub profile: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub domain: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "8")]
    pub value_preview: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub expiry: ::core::option::Option<EvidenceTime>,
    #[prost(bool, tag = "10")]
    pub secure: bool,
    #[prost(bool, tag = "11")]
    pub http_only: bool,
    #[prost(sint64, optional, tag = "12")]
    pub same_site: ::core::option::Option<i64>,
    #[prost(string, optional, tag = "13")]
    pub decryption_status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub decryption_detail: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserSessionTab {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub browser: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub profile: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub url: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub title: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(sint32, tag = "8")]
    pub window_index: i32,
    #[prost(sint32, tag = "9")]
    pub tab_index: i32,
    #[prost(message, optional, tag = "10")]
    pub last_active: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserPassword {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub browser: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub profile: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub url: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub username: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "8")]
    pub password_preview: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub created_at: ::core::option::Option<EvidenceTime>,
    #[prost(uint64, tag = "10")]
    pub times_used: u64,
    #[prost(string, optional, tag = "11")]
    pub decryption_status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub decryption_detail: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserExtension {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub browser: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub profile: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub source_profile: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "9")]
    pub version: ::prost::alloc::string::String,
    #[prost(bool, tag = "10")]
    pub active: bool,
    #[prost(bool, tag = "11")]
    pub user_disabled: bool,
    #[prost(message, optional, tag = "12")]
    pub install_date: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "13")]
    pub update_date: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "14")]
    pub signed_state: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "15")]
    pub permissions: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BrowserHistorySummaryResponse {
    #[prost(oneof = "browser_history_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<browser_history_summary_response::Result>,
}
/// Nested message and enum types in `BrowserHistorySummaryResponse`.
pub mod browser_history_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::BrowserHistorySummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceSetRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub import_set_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceSetListItem {
    #[prost(string, tag = "1")]
    pub import_set_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub state: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub member_count: u32,
    #[prost(uint32, tag = "5")]
    pub ready_count: u32,
    #[prost(uint32, tag = "6")]
    pub failed_count: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceSetSummary {
    #[prost(string, tag = "1")]
    pub import_set_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub state: ::prost::alloc::string::String,
    #[prost(uint32, tag = "4")]
    pub member_count: u32,
    #[prost(uint32, tag = "5")]
    pub ready_count: u32,
    #[prost(uint32, tag = "6")]
    pub failed_count: u32,
    #[prost(string, tag = "7")]
    pub capability_level: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "8")]
    pub manifest_digest: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "9")]
    pub manifest_schema_version: ::core::option::Option<u32>,
    #[prost(message, optional, tag = "10")]
    pub collected_at: ::core::option::Option<EvidenceTime>,
    #[prost(message, repeated, tag = "11")]
    pub members: ::prost::alloc::vec::Vec<LinuxEvidenceSetMemberSummary>,
    #[prost(message, repeated, tag = "12")]
    pub scopes: ::prost::alloc::vec::Vec<LinuxTopologyScopeSummary>,
    #[prost(message, repeated, tag = "13")]
    pub edges: ::prost::alloc::vec::Vec<LinuxTopologyEdgeSummary>,
    #[prost(message, repeated, tag = "14")]
    pub derived_sources: ::prost::alloc::vec::Vec<LinuxDerivedSourceSummary>,
    #[prost(message, repeated, tag = "15")]
    pub mdraid_arrays: ::prost::alloc::vec::Vec<LinuxMdRaidArray>,
    #[prost(string, repeated, tag = "16")]
    pub diagnostics: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxMdRaidArray {
    #[prost(string, tag = "1")]
    pub array_uuid: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(sint32, tag = "3")]
    pub level: i32,
    #[prost(uint32, tag = "4")]
    pub layout: u32,
    #[prost(uint32, tag = "5")]
    pub chunk_sectors: u32,
    #[prost(uint32, tag = "6")]
    pub raid_disks: u32,
    #[prost(uint64, tag = "7")]
    pub min_data_size_sectors: u64,
    #[prost(bool, tag = "8")]
    pub capacity_mismatch: bool,
    #[prost(string, tag = "9")]
    pub filesystem: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "10")]
    pub members: ::prost::alloc::vec::Vec<LinuxMdRaidMember>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxMdRaidMember {
    #[prost(uint32, tag = "1")]
    pub dev_number: u32,
    #[prost(string, tag = "2")]
    pub vg_name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub lv_name: ::prost::alloc::string::String,
    #[prost(uint64, tag = "4")]
    pub data_offset_sectors: u64,
    #[prost(uint64, tag = "5")]
    pub data_size_sectors: u64,
    #[prost(uint64, tag = "6")]
    pub super_offset_sectors: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceSetMemberSummary {
    #[prost(uint32, tag = "1")]
    pub member_index: u32,
    #[prost(string, optional, tag = "2")]
    pub data_source_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "3")]
    pub source_name: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub source_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub import_state: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub hash_status: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub provenance_status: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "9")]
    pub hostname: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub operating_system: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub os_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub kernel_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "13")]
    pub addresses: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "14")]
    pub roles: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "15")]
    pub services: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "16")]
    pub containers: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "17")]
    pub diagnostics: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxTopologyScopeSummary {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub identity_state: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub status: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub evidence_completeness: ::prost::alloc::string::String,
    #[prost(uint32, tag = "7")]
    pub member_count: u32,
    #[prost(string, repeated, tag = "8")]
    pub member_source_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "9")]
    pub member_roles: ::prost::alloc::vec::Vec<LinuxTopologyMemberSummary>,
    #[prost(string, repeated, tag = "10")]
    pub diagnostics: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxTopologyMemberSummary {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub role: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "3")]
    pub member_index: ::core::option::Option<u32>,
    #[prost(string, tag = "4")]
    pub confidence: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxTopologyEdgeSummary {
    #[prost(string, tag = "1")]
    pub source_scope_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub target_scope_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub confidence: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub provenance: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxDerivedSourceSummary {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub import_state: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub provenance_status: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub source_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceSets {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<LinuxEvidenceSetListItem>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceSetsResponse {
    #[prost(oneof = "linux_evidence_sets_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<linux_evidence_sets_response::Result>,
}
/// Nested message and enum types in `LinuxEvidenceSetsResponse`.
pub mod linux_evidence_sets_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LinuxEvidenceSets),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceSetSummaryResponse {
    #[prost(oneof = "linux_evidence_set_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<linux_evidence_set_summary_response::Result>,
}
/// Nested message and enum types in `LinuxEvidenceSetSummaryResponse`.
pub mod linux_evidence_set_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LinuxEvidenceSetSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KubernetesClusterSummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(string, optional, tag = "2")]
    pub scope_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub scope_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "4")]
    pub selected_data_source_id: ::prost::alloc::string::String,
    #[prost(uint32, tag = "5")]
    pub expected_member_count: u32,
    #[prost(uint32, tag = "6")]
    pub ready_member_count: u32,
    #[prost(uint32, tag = "7")]
    pub control_plane_member_count: u32,
    #[prost(uint64, tag = "8")]
    pub artifact_count: u64,
    #[prost(message, repeated, tag = "9")]
    pub nodes: ::prost::alloc::vec::Vec<KubernetesClusterNode>,
    #[prost(message, repeated, tag = "10")]
    pub artifacts: ::prost::alloc::vec::Vec<KubernetesClusterArtifact>,
    #[prost(string, repeated, tag = "11")]
    pub diagnostics: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KubernetesClusterNode {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub source_name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub node_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "4")]
    pub control_plane: bool,
    #[prost(uint64, tag = "5")]
    pub artifact_count: u64,
    #[prost(uint64, tag = "6")]
    pub parsed_artifact_count: u64,
    #[prost(uint64, tag = "7")]
    pub failed_artifact_count: u64,
    #[prost(enumeration = "ParseStatus", tag = "8")]
    pub status: i32,
    #[prost(string, repeated, tag = "9")]
    pub diagnostics: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KubernetesClusterArtifact {
    #[prost(string, tag = "1")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub kind: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub size: u64,
    #[prost(bool, tag = "6")]
    pub deleted: bool,
    #[prost(bool, tag = "7")]
    pub encrypted: bool,
    #[prost(enumeration = "ParseStatus", tag = "8")]
    pub status: i32,
    #[prost(string, optional, tag = "9")]
    pub detail: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "10")]
    pub diagnostics: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KubernetesClusterSummaryResponse {
    #[prost(oneof = "kubernetes_cluster_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<kubernetes_cluster_summary_response::Result>,
}
/// Nested message and enum types in `KubernetesClusterSummaryResponse`.
pub mod kubernetes_cluster_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::KubernetesClusterSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmailExtractionSummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(uint64, tag = "2")]
    pub total: u64,
    #[prost(message, repeated, tag = "3")]
    pub messages: ::prost::alloc::vec::Vec<EmailMessage>,
    #[prost(message, repeated, tag = "4")]
    pub accounts: ::prost::alloc::vec::Vec<EmailAccount>,
    #[prost(message, optional, tag = "5")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "6")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmailAccount {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub account: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub email: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub incoming_server: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub outgoing_server: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "8")]
    pub incoming_port: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "9")]
    pub outgoing_port: ::core::option::Option<u32>,
    #[prost(bool, optional, tag = "10")]
    pub incoming_ssl: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "11")]
    pub outgoing_ssl: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "12")]
    pub password: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub password_status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub password_algorithm: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "15")]
    pub mail_client: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmailAttachment {
    #[prost(string, tag = "1")]
    pub file_name: ::prost::alloc::string::String,
    #[prost(uint64, optional, tag = "2")]
    pub size: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "3")]
    pub mime_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub content_id: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmailHeader {
    #[prost(string, tag = "1")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub value: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmailMessage {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub sent_at: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "5")]
    pub received_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "6")]
    pub from: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "7")]
    pub to: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "8")]
    pub cc: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "9")]
    pub bcc: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub reply_to: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub return_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "12")]
    pub subject: ::prost::alloc::string::String,
    #[prost(string, tag = "13")]
    pub message_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "14")]
    pub in_reply_to: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "15")]
    pub references: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "16")]
    pub attachments: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "17")]
    pub attachment_details: ::prost::alloc::vec::Vec<EmailAttachment>,
    #[prost(message, repeated, tag = "18")]
    pub headers: ::prost::alloc::vec::Vec<EmailHeader>,
    #[prost(string, tag = "19")]
    pub body_preview: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "20")]
    pub body_plain: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "21")]
    pub body_html: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "22")]
    pub x_mailer: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "23")]
    pub mail_client: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "24")]
    pub x_originating_ip: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "25")]
    pub container_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "26")]
    pub message_index: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "27")]
    pub message_class: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "28")]
    pub content_status: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "29")]
    pub attachment_count: u64,
    #[prost(bool, optional, tag = "30")]
    pub is_deleted: ::core::option::Option<bool>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EmailExtractionSummaryResponse {
    #[prost(oneof = "email_extraction_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<email_extraction_summary_response::Result>,
}
/// Nested message and enum types in `EmailExtractionSummaryResponse`.
pub mod email_extraction_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EmailExtractionSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvtxEventRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
    #[prost(enumeration = "EvtxEventView", optional, tag = "5")]
    pub view: ::core::option::Option<i32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvtxEventSummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(uint64, tag = "2")]
    pub page_total: u64,
    #[prost(uint64, tag = "3")]
    pub boot_shutdown_count: u64,
    #[prost(uint64, tag = "4")]
    pub logon_logoff_count: u64,
    #[prost(uint64, tag = "5")]
    pub privilege_escalation_count: u64,
    #[prost(uint64, tag = "6")]
    pub process_execution_count: u64,
    #[prost(uint64, tag = "7")]
    pub account_management_count: u64,
    #[prost(uint64, tag = "8")]
    pub scheduled_task_count: u64,
    #[prost(uint64, tag = "9")]
    pub application_crash_count: u64,
    #[prost(uint64, tag = "10")]
    pub software_installation_count: u64,
    #[prost(uint64, tag = "11")]
    pub other_count: u64,
    #[prost(uint64, tag = "12")]
    pub total_count: u64,
    #[prost(message, repeated, tag = "13")]
    pub boot_events: ::prost::alloc::vec::Vec<EvtxBootEvent>,
    #[prost(message, repeated, tag = "14")]
    pub security_events: ::prost::alloc::vec::Vec<EvtxSecurityEvent>,
    #[prost(message, repeated, tag = "15")]
    pub application_events: ::prost::alloc::vec::Vec<EvtxApplicationEvent>,
    #[prost(message, optional, tag = "16")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "17")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvtxBootEvent {
    #[prost(message, optional, tag = "1")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(uint32, tag = "2")]
    pub event_id: u32,
    #[prost(uint64, optional, tag = "3")]
    pub record_id: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "4")]
    pub provider: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub note: ::prost::alloc::string::String,
    #[prost(map = "string, string", tag = "8")]
    pub details:
        ::std::collections::HashMap<::prost::alloc::string::String, ::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvtxSecurityEvent {
    #[prost(message, optional, tag = "1")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(uint32, tag = "2")]
    pub event_id: u32,
    #[prost(uint64, optional, tag = "3")]
    pub record_id: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "4")]
    pub provider: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub target_user: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub subject_user: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub logon_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub ip_address: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub workstation: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub failure_reason: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub process_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub parent_process_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "15")]
    pub task_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "16")]
    pub privilege_list: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "17")]
    pub member_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(map = "string, string", tag = "18")]
    pub details:
        ::std::collections::HashMap<::prost::alloc::string::String, ::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvtxApplicationEvent {
    #[prost(message, optional, tag = "1")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(uint32, tag = "2")]
    pub event_id: u32,
    #[prost(uint64, optional, tag = "3")]
    pub record_id: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "4")]
    pub provider: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub application: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub fault_module: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub product_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub manufacturer: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(map = "string, string", tag = "11")]
    pub details:
        ::std::collections::HashMap<::prost::alloc::string::String, ::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvtxEventSummaryResponse {
    #[prost(oneof = "evtx_event_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<evtx_event_summary_response::Result>,
}
/// Nested message and enum types in `EvtxEventSummaryResponse`.
pub mod evtx_event_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EvtxEventSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceEventsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub import_set_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint32, tag = "4")]
    pub limit: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceEvent {
    #[prost(string, tag = "1")]
    pub event_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_object_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub event_type: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub event_time: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "6")]
    pub observed_time: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "7")]
    pub ingest_time: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "8")]
    pub timezone: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(sint64, optional, tag = "9")]
    pub clock_skew_seconds: ::core::option::Option<i64>,
    #[prost(string, optional, tag = "10")]
    pub native_sequence: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub actor: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub resource: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub action: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub outcome: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "15")]
    pub parser_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "16")]
    pub parser_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "17")]
    pub raw_digest: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(float, optional, tag = "18")]
    pub confidence: ::core::option::Option<f32>,
    #[prost(string, tag = "19")]
    pub completeness: ::prost::alloc::string::String,
    #[prost(string, tag = "20")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "21")]
    pub description: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceEvents {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<LinuxEvidenceEvent>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxEvidenceEventsResponse {
    #[prost(oneof = "linux_evidence_events_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<linux_evidence_events_response::Result>,
}
/// Nested message and enum types in `LinuxEvidenceEventsResponse`.
pub mod linux_evidence_events_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LinuxEvidenceEvents),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum EvtxEventView {
    Unspecified = 0,
    Boot = 1,
    Logon = 2,
    Process = 3,
    Account = 4,
    Application = 5,
}
impl EvtxEventView {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            EvtxEventView::Unspecified => "EVTX_EVENT_VIEW_UNSPECIFIED",
            EvtxEventView::Boot => "EVTX_EVENT_VIEW_BOOT",
            EvtxEventView::Logon => "EVTX_EVENT_VIEW_LOGON",
            EvtxEventView::Process => "EVTX_EVENT_VIEW_PROCESS",
            EvtxEventView::Account => "EVTX_EVENT_VIEW_ACCOUNT",
            EvtxEventView::Application => "EVTX_EVENT_VIEW_APPLICATION",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "EVTX_EVENT_VIEW_UNSPECIFIED" => Some(Self::Unspecified),
            "EVTX_EVENT_VIEW_BOOT" => Some(Self::Boot),
            "EVTX_EVENT_VIEW_LOGON" => Some(Self::Logon),
            "EVTX_EVENT_VIEW_PROCESS" => Some(Self::Process),
            "EVTX_EVENT_VIEW_ACCOUNT" => Some(Self::Account),
            "EVTX_EVENT_VIEW_APPLICATION" => Some(Self::Application),
            _ => None,
        }
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct VerificationChainStatus {
    #[prost(string, tag = "1")]
    pub chain: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub display_name: ::prost::alloc::string::String,
    #[prost(enumeration = "SupportMaturity", tag = "3")]
    pub maturity: i32,
    #[prost(enumeration = "GuaranteeLevel", tag = "4")]
    pub guarantee_level: i32,
    #[prost(string, tag = "5")]
    pub fixture_tier: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub expected_json_version: ::prost::alloc::string::String,
    #[prost(uint32, tag = "7")]
    pub verified_sample_count: u32,
    #[prost(enumeration = "VerificationResult", tag = "8")]
    pub result: i32,
    #[prost(string, repeated, tag = "9")]
    pub notes: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ParserSupportMatrixSummary {
    #[prost(uint32, tag = "1")]
    pub ga_count: u32,
    #[prost(uint32, tag = "2")]
    pub beta_count: u32,
    #[prost(uint32, tag = "3")]
    pub experimental_count: u32,
    #[prost(uint32, tag = "4")]
    pub unsupported_count: u32,
    #[prost(uint32, tag = "5")]
    pub documented_limit_count: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ParserSupportMatrixEntry {
    #[prost(string, tag = "1")]
    pub chain: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub platform: ::prost::alloc::string::String,
    #[prost(enumeration = "SupportMaturity", tag = "3")]
    pub maturity: i32,
    #[prost(string, repeated, tag = "4")]
    pub verified_samples: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub baseline: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub guarantee_summary: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "7")]
    pub notes: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct KnownLimitation {
    #[prost(string, tag = "1")]
    pub category: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub item: ::prost::alloc::string::String,
    #[prost(enumeration = "LimitationStatus", tag = "3")]
    pub status: i32,
    #[prost(string, tag = "4")]
    pub summary: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "5")]
    pub affected_chains: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub source_doc: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BenchmarkSnapshot {
    #[prost(string, tag = "1")]
    pub dataset_level: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub scenario: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub p95_ms: u32,
    #[prost(uint32, optional, tag = "4")]
    pub memory_peak_mb: ::core::option::Option<u32>,
    #[prost(string, tag = "5")]
    pub baseline_version: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BenchmarkRequiredCheck {
    #[prost(string, tag = "1")]
    pub dataset_level: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub scenario: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub threshold_p95_ms: u32,
    #[prost(uint32, optional, tag = "4")]
    pub measured_p95_ms: ::core::option::Option<u32>,
    #[prost(enumeration = "BenchmarkRequirementStatus", tag = "5")]
    pub status: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BenchmarkSummary {
    #[prost(string, tag = "1")]
    pub host_profile: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub baseline_version: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub last_verified_at: ::core::option::Option<EvidenceTime>,
    #[prost(message, repeated, tag = "4")]
    pub scenarios: ::prost::alloc::vec::Vec<BenchmarkSnapshot>,
    #[prost(message, repeated, tag = "5")]
    pub required_checks: ::prost::alloc::vec::Vec<BenchmarkRequiredCheck>,
    #[prost(uint32, tag = "6")]
    pub covered_required_count: u32,
    #[prost(uint32, tag = "7")]
    pub missing_required_count: u32,
    #[prost(uint32, tag = "8")]
    pub exceeded_required_count: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SecurityAuditEntry {
    #[prost(string, tag = "1")]
    pub action: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub resource_type: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub resource_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "4")]
    pub created_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "5")]
    pub summary: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "6")]
    pub sensitive: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SecurityAuditSummary {
    #[prost(bool, tag = "1")]
    pub export_overwrite_default: bool,
    #[prost(bool, tag = "2")]
    pub export_path_guard_enabled: bool,
    #[prost(bool, tag = "3")]
    pub stdio_command_whitelist_enforced: bool,
    #[prost(bool, tag = "4")]
    pub sse_https_only: bool,
    #[prost(bool, tag = "5")]
    pub embedded_credentials_blocked: bool,
    #[prost(bool, tag = "6")]
    pub media_handle_scoped: bool,
    #[prost(bool, tag = "7")]
    pub error_redaction_enabled: bool,
    #[prost(bool, tag = "8")]
    pub audit_log_required: bool,
    #[prost(uint32, tag = "9")]
    pub audit_event_count: u32,
    #[prost(uint32, tag = "10")]
    pub sensitive_audit_event_count: u32,
    #[prost(message, repeated, tag = "11")]
    pub recent_audit_entries: ::prost::alloc::vec::Vec<SecurityAuditEntry>,
    #[prost(string, repeated, tag = "12")]
    pub notes: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ErrorTaxonomyEntry {
    #[prost(string, tag = "1")]
    pub category: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub severity: ::prost::alloc::string::String,
    #[prost(bool, tag = "3")]
    pub recoverable: bool,
    #[prost(string, repeated, tag = "4")]
    pub examples: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub redaction_rule: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "6")]
    pub notes: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReleaseGateEntry {
    #[prost(string, tag = "1")]
    pub gate_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub title: ::prost::alloc::string::String,
    #[prost(enumeration = "ReleaseGateStatus", tag = "3")]
    pub status: i32,
    #[prost(string, tag = "4")]
    pub evidence: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub detail: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReleaseScoreBreakdownEntry {
    #[prost(string, tag = "1")]
    pub dimension: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub max_score: u32,
    #[prost(uint32, tag = "3")]
    pub actual_score: u32,
    #[prost(string, repeated, tag = "4")]
    pub deductions: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ReleaseScorecard {
    #[prost(uint32, tag = "1")]
    pub total_score: u32,
    #[prost(string, tag = "2")]
    pub grade: ::prost::alloc::string::String,
    #[prost(uint32, tag = "3")]
    pub verification_score: u32,
    #[prost(uint32, tag = "4")]
    pub correlation_score: u32,
    #[prost(uint32, tag = "5")]
    pub performance_score: u32,
    #[prost(uint32, tag = "6")]
    pub security_score: u32,
    #[prost(message, repeated, tag = "7")]
    pub breakdown: ::prost::alloc::vec::Vec<ReleaseScoreBreakdownEntry>,
    #[prost(string, repeated, tag = "8")]
    pub blockers: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "9")]
    pub residual_risks: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CorrelationFamilyCoverage {
    #[prost(string, tag = "1")]
    pub family: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub display_name: ::prost::alloc::string::String,
    #[prost(enumeration = "CorrelationCoverageStatus", tag = "3")]
    pub status: i32,
    #[prost(uint32, tag = "4")]
    pub lead_count: u32,
    #[prost(uint32, tag = "5")]
    pub high_confidence_lead_count: u32,
    #[prost(uint32, tag = "6")]
    pub review_lead_count: u32,
    #[prost(uint32, tag = "7")]
    pub cluster_count: u32,
    #[prost(string, repeated, tag = "8")]
    pub sample_signals: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GovernanceRuntimeSignals {
    #[prost(uint32, tag = "1")]
    pub data_source_count: u32,
    #[prost(uint32, tag = "2")]
    pub hashed_data_source_count: u32,
    #[prost(uint32, tag = "3")]
    pub pending_hash_data_source_count: u32,
    #[prost(uint32, tag = "4")]
    pub warning_data_source_count: u32,
    #[prost(uint32, tag = "5")]
    pub running_job_count: u32,
    #[prost(uint32, tag = "6")]
    pub partial_job_count: u32,
    #[prost(uint32, tag = "7")]
    pub failed_job_count: u32,
    #[prost(uint32, tag = "8")]
    pub report_count: u32,
    #[prost(bool, tag = "9")]
    pub correlation_snapshot_available: bool,
    #[prost(uint32, tag = "10")]
    pub correlation_lead_count: u32,
    #[prost(uint32, tag = "11")]
    pub correlation_high_confidence_lead_count: u32,
    #[prost(uint32, tag = "12")]
    pub correlation_review_lead_count: u32,
    #[prost(uint32, tag = "13")]
    pub correlation_cluster_count: u32,
    #[prost(uint32, tag = "14")]
    pub correlation_rule_family_count: u32,
    #[prost(uint32, tag = "15")]
    pub correlation_covered_family_count: u32,
    #[prost(uint32, tag = "16")]
    pub correlation_high_confidence_family_count: u32,
    #[prost(message, repeated, tag = "17")]
    pub correlation_family_coverage: ::prost::alloc::vec::Vec<CorrelationFamilyCoverage>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GovernanceFactSource {
    #[prost(string, tag = "1")]
    pub area: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub fact_file: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub fact_kind: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "4")]
    pub derived_outputs: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "5")]
    pub last_verified_at: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GovernanceRuntimeSubcheck {
    #[prost(string, tag = "1")]
    pub check_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub title: ::prost::alloc::string::String,
    #[prost(enumeration = "ReleaseGateStatus", tag = "3")]
    pub status: i32,
    #[prost(string, tag = "4")]
    pub evidence: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub detail: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GovernanceRuntimeCheck {
    #[prost(string, tag = "1")]
    pub check_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub title: ::prost::alloc::string::String,
    #[prost(enumeration = "ReleaseGateStatus", tag = "3")]
    pub status: i32,
    #[prost(string, tag = "4")]
    pub evidence: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub detail: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "6")]
    pub checked_at: ::core::option::Option<EvidenceTime>,
    #[prost(message, repeated, tag = "7")]
    pub sub_checks: ::prost::alloc::vec::Vec<GovernanceRuntimeSubcheck>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GovernanceRuntimeResults {
    #[prost(message, optional, tag = "1")]
    pub checked_at: ::core::option::Option<EvidenceTime>,
    #[prost(message, repeated, tag = "2")]
    pub checks: ::prost::alloc::vec::Vec<GovernanceRuntimeCheck>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GovernanceSnapshot {
    #[prost(message, optional, tag = "1")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(message, repeated, tag = "2")]
    pub fact_sources: ::prost::alloc::vec::Vec<GovernanceFactSource>,
    #[prost(message, optional, tag = "3")]
    pub runtime_results: ::core::option::Option<GovernanceRuntimeResults>,
    #[prost(message, repeated, tag = "4")]
    pub verification_chains: ::prost::alloc::vec::Vec<VerificationChainStatus>,
    #[prost(message, optional, tag = "5")]
    pub support_matrix: ::core::option::Option<ParserSupportMatrixSummary>,
    #[prost(message, repeated, tag = "6")]
    pub support_matrix_entries: ::prost::alloc::vec::Vec<ParserSupportMatrixEntry>,
    #[prost(message, repeated, tag = "7")]
    pub known_limitations: ::prost::alloc::vec::Vec<KnownLimitation>,
    #[prost(message, optional, tag = "8")]
    pub benchmark: ::core::option::Option<BenchmarkSummary>,
    #[prost(message, optional, tag = "9")]
    pub security: ::core::option::Option<SecurityAuditSummary>,
    #[prost(message, repeated, tag = "10")]
    pub error_taxonomy_entries: ::prost::alloc::vec::Vec<ErrorTaxonomyEntry>,
    #[prost(message, repeated, tag = "11")]
    pub release_gates: ::prost::alloc::vec::Vec<ReleaseGateEntry>,
    #[prost(message, optional, tag = "12")]
    pub release_scorecard: ::core::option::Option<ReleaseScorecard>,
    #[prost(message, optional, tag = "13")]
    pub runtime_signals: ::core::option::Option<GovernanceRuntimeSignals>,
    #[prost(message, optional, tag = "14")]
    pub graph_statistics: ::core::option::Option<GraphStatistics>,
    #[prost(message, optional, tag = "15")]
    pub platform_coverage: ::core::option::Option<PlatformCoverage>,
    #[prost(message, optional, tag = "16")]
    pub batch_status: ::core::option::Option<BatchStatus>,
    #[prost(message, optional, tag = "17")]
    pub notebook_stats: ::core::option::Option<NotebookStatistics>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GraphStatistics {
    #[prost(map = "string, uint64", tag = "1")]
    pub node_count_by_type: ::std::collections::HashMap<::prost::alloc::string::String, u64>,
    #[prost(map = "string, uint64", tag = "2")]
    pub edge_count_by_type: ::std::collections::HashMap<::prost::alloc::string::String, u64>,
    #[prost(uint64, tag = "3")]
    pub total_nodes: u64,
    #[prost(uint64, tag = "4")]
    pub total_edges: u64,
    #[prost(double, tag = "5")]
    pub density: f64,
    #[prost(uint64, tag = "6")]
    pub largest_component_size: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PlatformCoverage {
    #[prost(uint32, tag = "1")]
    pub windows_artifact_families: u32,
    #[prost(uint32, tag = "2")]
    pub linux_artifact_families: u32,
    #[prost(uint32, tag = "3")]
    pub cross_platform_artifact_families: u32,
    #[prost(uint32, tag = "4")]
    pub unknown_artifact_families: u32,
    #[prost(uint32, tag = "5")]
    pub total_families: u32,
    #[prost(string, repeated, tag = "6")]
    pub windows_families: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "7")]
    pub linux_families: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "8")]
    pub cross_platform_families: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "9")]
    pub unknown_families: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BatchStatus {
    #[prost(uint32, tag = "1")]
    pub active_jobs: u32,
    #[prost(uint32, tag = "2")]
    pub completed_jobs: u32,
    #[prost(uint32, tag = "3")]
    pub failed_jobs: u32,
    #[prost(uint32, tag = "4")]
    pub queued_jobs: u32,
    #[prost(uint32, tag = "5")]
    pub total_jobs: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NotebookStatistics {
    #[prost(uint32, tag = "1")]
    pub entry_count: u32,
    #[prost(uint32, tag = "2")]
    pub citation_count: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FamilyCount {
    #[prost(string, tag = "1")]
    pub family: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CorrelationOverview {
    #[prost(uint32, tag = "1")]
    pub node_count: u32,
    #[prost(uint32, tag = "2")]
    pub edge_count: u32,
    #[prost(uint32, tag = "3")]
    pub cluster_count: u32,
    #[prost(uint32, tag = "4")]
    pub lead_count: u32,
    #[prost(message, repeated, tag = "5")]
    pub family_coverage: ::prost::alloc::vec::Vec<CorrelationFamilyCoverage>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CaseOverview {
    #[prost(message, optional, tag = "1")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(message, repeated, tag = "2")]
    pub data_sources: ::prost::alloc::vec::Vec<super::super::sources::v1::DataSourceSummary>,
    #[prost(uint64, tag = "3")]
    pub timeline_event_count: u64,
    #[prost(message, repeated, tag = "4")]
    pub artifact_family_counts: ::prost::alloc::vec::Vec<FamilyCount>,
    #[prost(message, optional, tag = "5")]
    pub correlation_statistics: ::core::option::Option<CorrelationOverview>,
    #[prost(message, optional, tag = "6")]
    pub platform_coverage: ::core::option::Option<PlatformCoverage>,
    #[prost(message, optional, tag = "7")]
    pub batch_status: ::core::option::Option<BatchStatus>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GovernanceSnapshotResponse {
    #[prost(oneof = "governance_snapshot_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<governance_snapshot_response::Result>,
}
/// Nested message and enum types in `GovernanceSnapshotResponse`.
pub mod governance_snapshot_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::GovernanceSnapshot),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CaseOverviewResponse {
    #[prost(oneof = "case_overview_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<case_overview_response::Result>,
}
/// Nested message and enum types in `CaseOverviewResponse`.
pub mod case_overview_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::CaseOverview),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum GuaranteeLevel {
    Unspecified = 0,
    Guaranteed = 1,
    BestEffort = 2,
    Experimental = 3,
    NotGuaranteed = 4,
}
impl GuaranteeLevel {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            GuaranteeLevel::Unspecified => "GUARANTEE_LEVEL_UNSPECIFIED",
            GuaranteeLevel::Guaranteed => "GUARANTEE_LEVEL_GUARANTEED",
            GuaranteeLevel::BestEffort => "GUARANTEE_LEVEL_BEST_EFFORT",
            GuaranteeLevel::Experimental => "GUARANTEE_LEVEL_EXPERIMENTAL",
            GuaranteeLevel::NotGuaranteed => "GUARANTEE_LEVEL_NOT_GUARANTEED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "GUARANTEE_LEVEL_UNSPECIFIED" => Some(Self::Unspecified),
            "GUARANTEE_LEVEL_GUARANTEED" => Some(Self::Guaranteed),
            "GUARANTEE_LEVEL_BEST_EFFORT" => Some(Self::BestEffort),
            "GUARANTEE_LEVEL_EXPERIMENTAL" => Some(Self::Experimental),
            "GUARANTEE_LEVEL_NOT_GUARANTEED" => Some(Self::NotGuaranteed),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum SupportMaturity {
    Unspecified = 0,
    Ga = 1,
    Beta = 2,
    Experimental = 3,
    Unsupported = 4,
}
impl SupportMaturity {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            SupportMaturity::Unspecified => "SUPPORT_MATURITY_UNSPECIFIED",
            SupportMaturity::Ga => "SUPPORT_MATURITY_GA",
            SupportMaturity::Beta => "SUPPORT_MATURITY_BETA",
            SupportMaturity::Experimental => "SUPPORT_MATURITY_EXPERIMENTAL",
            SupportMaturity::Unsupported => "SUPPORT_MATURITY_UNSUPPORTED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "SUPPORT_MATURITY_UNSPECIFIED" => Some(Self::Unspecified),
            "SUPPORT_MATURITY_GA" => Some(Self::Ga),
            "SUPPORT_MATURITY_BETA" => Some(Self::Beta),
            "SUPPORT_MATURITY_EXPERIMENTAL" => Some(Self::Experimental),
            "SUPPORT_MATURITY_UNSUPPORTED" => Some(Self::Unsupported),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum LimitationStatus {
    Unspecified = 0,
    Partial = 1,
    Unsupported = 2,
    NotGuaranteed = 3,
}
impl LimitationStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            LimitationStatus::Unspecified => "LIMITATION_STATUS_UNSPECIFIED",
            LimitationStatus::Partial => "LIMITATION_STATUS_PARTIAL",
            LimitationStatus::Unsupported => "LIMITATION_STATUS_UNSUPPORTED",
            LimitationStatus::NotGuaranteed => "LIMITATION_STATUS_NOT_GUARANTEED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "LIMITATION_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "LIMITATION_STATUS_PARTIAL" => Some(Self::Partial),
            "LIMITATION_STATUS_UNSUPPORTED" => Some(Self::Unsupported),
            "LIMITATION_STATUS_NOT_GUARANTEED" => Some(Self::NotGuaranteed),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum VerificationResult {
    Unspecified = 0,
    Passed = 1,
    Partial = 2,
    Pending = 3,
    Failed = 4,
}
impl VerificationResult {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            VerificationResult::Unspecified => "VERIFICATION_RESULT_UNSPECIFIED",
            VerificationResult::Passed => "VERIFICATION_RESULT_PASSED",
            VerificationResult::Partial => "VERIFICATION_RESULT_PARTIAL",
            VerificationResult::Pending => "VERIFICATION_RESULT_PENDING",
            VerificationResult::Failed => "VERIFICATION_RESULT_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "VERIFICATION_RESULT_UNSPECIFIED" => Some(Self::Unspecified),
            "VERIFICATION_RESULT_PASSED" => Some(Self::Passed),
            "VERIFICATION_RESULT_PARTIAL" => Some(Self::Partial),
            "VERIFICATION_RESULT_PENDING" => Some(Self::Pending),
            "VERIFICATION_RESULT_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum BenchmarkRequirementStatus {
    Unspecified = 0,
    Covered = 1,
    Missing = 2,
    Exceeded = 3,
}
impl BenchmarkRequirementStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            BenchmarkRequirementStatus::Unspecified => "BENCHMARK_REQUIREMENT_STATUS_UNSPECIFIED",
            BenchmarkRequirementStatus::Covered => "BENCHMARK_REQUIREMENT_STATUS_COVERED",
            BenchmarkRequirementStatus::Missing => "BENCHMARK_REQUIREMENT_STATUS_MISSING",
            BenchmarkRequirementStatus::Exceeded => "BENCHMARK_REQUIREMENT_STATUS_EXCEEDED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "BENCHMARK_REQUIREMENT_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "BENCHMARK_REQUIREMENT_STATUS_COVERED" => Some(Self::Covered),
            "BENCHMARK_REQUIREMENT_STATUS_MISSING" => Some(Self::Missing),
            "BENCHMARK_REQUIREMENT_STATUS_EXCEEDED" => Some(Self::Exceeded),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum ReleaseGateStatus {
    Unspecified = 0,
    Passed = 1,
    Warning = 2,
    Blocked = 3,
}
impl ReleaseGateStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            ReleaseGateStatus::Unspecified => "RELEASE_GATE_STATUS_UNSPECIFIED",
            ReleaseGateStatus::Passed => "RELEASE_GATE_STATUS_PASSED",
            ReleaseGateStatus::Warning => "RELEASE_GATE_STATUS_WARNING",
            ReleaseGateStatus::Blocked => "RELEASE_GATE_STATUS_BLOCKED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "RELEASE_GATE_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "RELEASE_GATE_STATUS_PASSED" => Some(Self::Passed),
            "RELEASE_GATE_STATUS_WARNING" => Some(Self::Warning),
            "RELEASE_GATE_STATUS_BLOCKED" => Some(Self::Blocked),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum CorrelationCoverageStatus {
    Unspecified = 0,
    Covered = 1,
    Review = 2,
    Missing = 3,
}
impl CorrelationCoverageStatus {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            CorrelationCoverageStatus::Unspecified => "CORRELATION_COVERAGE_STATUS_UNSPECIFIED",
            CorrelationCoverageStatus::Covered => "CORRELATION_COVERAGE_STATUS_COVERED",
            CorrelationCoverageStatus::Review => "CORRELATION_COVERAGE_STATUS_REVIEW",
            CorrelationCoverageStatus::Missing => "CORRELATION_COVERAGE_STATUS_MISSING",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "CORRELATION_COVERAGE_STATUS_UNSPECIFIED" => Some(Self::Unspecified),
            "CORRELATION_COVERAGE_STATUS_COVERED" => Some(Self::Covered),
            "CORRELATION_COVERAGE_STATUS_REVIEW" => Some(Self::Review),
            "CORRELATION_COVERAGE_STATUS_MISSING" => Some(Self::Missing),
            _ => None,
        }
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxArtifactSummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(uint64, tag = "2")]
    pub journal_count: u64,
    #[prost(uint64, tag = "3")]
    pub text_log_count: u64,
    #[prost(uint64, tag = "4")]
    pub login_count: u64,
    #[prost(uint64, tag = "5")]
    pub bash_command_count: u64,
    #[prost(uint64, tag = "6")]
    pub apt_event_count: u64,
    #[prost(uint64, tag = "7")]
    pub cron_job_count: u64,
    #[prost(uint64, tag = "8")]
    pub sudo_event_count: u64,
    #[prost(uint64, tag = "9")]
    pub system_config_count: u64,
    #[prost(uint64, tag = "10")]
    pub web_site_count: u64,
    #[prost(uint64, tag = "11")]
    pub web_access_log_count: u64,
    #[prost(uint64, tag = "12")]
    pub web_error_log_count: u64,
    #[prost(uint64, tag = "13")]
    pub web_finding_count: u64,
    #[prost(uint64, tag = "14")]
    pub mysql_config_count: u64,
    #[prost(uint64, tag = "15")]
    pub mysql_log_count: u64,
    #[prost(uint64, tag = "16")]
    pub mysql_finding_count: u64,
    #[prost(uint64, tag = "17")]
    pub total_count: u64,
    #[prost(bool, tag = "18")]
    pub truncated: bool,
    #[prost(float, tag = "19")]
    pub coverage_ratio: f32,
    #[prost(message, repeated, tag = "20")]
    pub journal_entries: ::prost::alloc::vec::Vec<LinuxJournalEntry>,
    #[prost(message, repeated, tag = "21")]
    pub login_records: ::prost::alloc::vec::Vec<LinuxLoginRecord>,
    #[prost(message, repeated, tag = "22")]
    pub bash_commands: ::prost::alloc::vec::Vec<LinuxBashCommand>,
    #[prost(message, repeated, tag = "23")]
    pub apt_events: ::prost::alloc::vec::Vec<LinuxAptEvent>,
    #[prost(message, repeated, tag = "24")]
    pub cron_jobs: ::prost::alloc::vec::Vec<LinuxCronJob>,
    #[prost(message, repeated, tag = "25")]
    pub sudo_events: ::prost::alloc::vec::Vec<LinuxSudoEvent>,
    #[prost(message, repeated, tag = "26")]
    pub system_configs: ::prost::alloc::vec::Vec<LinuxSystemConfig>,
    #[prost(message, repeated, tag = "27")]
    pub web_sites: ::prost::alloc::vec::Vec<LinuxWebSite>,
    #[prost(message, repeated, tag = "28")]
    pub web_access_logs: ::prost::alloc::vec::Vec<LinuxWebAccessLog>,
    #[prost(message, repeated, tag = "29")]
    pub web_error_logs: ::prost::alloc::vec::Vec<LinuxWebErrorLog>,
    #[prost(message, repeated, tag = "30")]
    pub web_findings: ::prost::alloc::vec::Vec<LinuxWebFinding>,
    #[prost(message, repeated, tag = "31")]
    pub mysql_configs: ::prost::alloc::vec::Vec<LinuxMysqlConfig>,
    #[prost(message, repeated, tag = "32")]
    pub mysql_logs: ::prost::alloc::vec::Vec<LinuxMysqlLogEntry>,
    #[prost(message, repeated, tag = "33")]
    pub mysql_findings: ::prost::alloc::vec::Vec<LinuxMysqlFinding>,
    #[prost(message, optional, tag = "34")]
    pub system_info: ::core::option::Option<LinuxSystemInfo>,
    #[prost(message, optional, tag = "35")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "36")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "37")]
    pub coverage_notes: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxSystemInfo {
    #[prost(string, optional, tag = "1")]
    pub os_pretty_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub os_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub os_version_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub hostname: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "5")]
    pub account_count: u64,
    #[prost(uint64, tag = "6")]
    pub user_account_count: u64,
    #[prost(uint64, tag = "7")]
    pub locked_account_count: u64,
    #[prost(string, repeated, tag = "8")]
    pub kernel_versions: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "9")]
    pub accounts: ::prost::alloc::vec::Vec<LinuxAccount>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxAccount {
    #[prost(string, tag = "1")]
    pub username: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "2")]
    pub uid: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub gid: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "4")]
    pub home: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub shell: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "6")]
    pub locked: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "7")]
    pub has_password: ::core::option::Option<bool>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxJournalEntry {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "5")]
    pub message: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub cmdline: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub boot_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub message_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub executable: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub systemd_unit: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub hostname: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub syslog_identifier: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub transport: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub machine_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "15")]
    pub cgroup: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "16")]
    pub invocation_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "17")]
    pub pid: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "18")]
    pub uid: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "19")]
    pub priority: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "20")]
    pub log_kind: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxLoginRecord {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub user: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub terminal: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub host: ::prost::alloc::string::String,
    #[prost(sint32, tag = "7")]
    pub pid: i32,
    #[prost(sint32, tag = "8")]
    pub record_type: i32,
    #[prost(string, optional, tag = "9")]
    pub record_kind: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "10")]
    pub uid: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "11")]
    pub failures: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "12")]
    pub fail_max: ::core::option::Option<u32>,
    #[prost(uint64, optional, tag = "13")]
    pub locktime_seconds: ::core::option::Option<u64>,
    #[prost(bool, optional, tag = "14")]
    pub lockout: ::core::option::Option<bool>,
    #[prost(message, optional, tag = "15")]
    pub login_time: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "16")]
    pub logout_time: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxBashCommand {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub command: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub line_number: u64,
    #[prost(message, optional, tag = "6")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxAptEvent {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub action: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub package: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub version: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "7")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxCronJob {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub schedule: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub command: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "6")]
    pub user: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "7")]
    pub source_file: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxSudoEvent {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub user: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub target_user: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub command: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub working_directory: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub terminal: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, tag = "9")]
    pub success: bool,
    #[prost(message, optional, tag = "10")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxSystemConfig {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub evidence_ref: ::core::option::Option<super::super::evidence::v1::EvidenceRef>,
    #[prost(string, tag = "4")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub config_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub line: ::prost::alloc::string::String,
    #[prost(uint64, tag = "7")]
    pub line_number: u64,
    #[prost(string, optional, tag = "8")]
    pub key: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub value: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub username: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "11")]
    pub uid: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "12")]
    pub gid: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "13")]
    pub home: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "14")]
    pub shell: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "15")]
    pub name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "16")]
    pub description: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "17")]
    pub state: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "18")]
    pub enabled: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "19")]
    pub masked: ::core::option::Option<bool>,
    #[prost(bool, optional, tag = "20")]
    pub static_unit: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "21")]
    pub unit_file: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "22")]
    pub exec_start: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "23")]
    pub exec_stop: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "24")]
    pub user: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "25")]
    pub group: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "26")]
    pub working_directory: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "27")]
    pub restart: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "28")]
    pub wanted_by: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "29")]
    pub required_by: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "30")]
    pub enablement_symlink: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxWebSite {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub server_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub site_name: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "6")]
    pub hostnames: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "7")]
    pub listen: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "8")]
    pub document_roots: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "9")]
    pub access_logs: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "10")]
    pub error_logs: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(uint64, tag = "11")]
    pub line_number: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxWebAccessLog {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub client_ip: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub vhost: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "6")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "7")]
    pub method: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub uri: ::prost::alloc::string::String,
    #[prost(string, tag = "9")]
    pub protocol: ::prost::alloc::string::String,
    #[prost(uint32, tag = "10")]
    pub status: u32,
    #[prost(uint64, optional, tag = "11")]
    pub response_bytes: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "12")]
    pub referer: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub user_agent: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, tag = "14")]
    pub line_number: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxWebErrorLog {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "5")]
    pub severity: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub message: ::prost::alloc::string::String,
    #[prost(uint64, tag = "7")]
    pub line_number: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxWebFinding {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub finding_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub severity: ::prost::alloc::string::String,
    #[prost(float, tag = "6")]
    pub confidence: f32,
    #[prost(string, tag = "7")]
    pub evidence: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "8")]
    pub client_ip: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub uri: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "10")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(uint64, tag = "11")]
    pub line_number: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxMysqlConfig {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub section: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub key: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub value: ::prost::alloc::string::String,
    #[prost(uint64, tag = "7")]
    pub line_number: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxMysqlLogEntry {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "5")]
    pub severity: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub thread_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "7")]
    pub message: ::prost::alloc::string::String,
    #[prost(uint64, tag = "8")]
    pub line_number: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxMysqlFinding {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub finding_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub severity: ::prost::alloc::string::String,
    #[prost(float, tag = "6")]
    pub confidence: f32,
    #[prost(string, tag = "7")]
    pub evidence: ::prost::alloc::string::String,
    #[prost(uint64, tag = "8")]
    pub line_number: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LinuxArtifactSummaryResponse {
    #[prost(oneof = "linux_artifact_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<linux_artifact_summary_response::Result>,
}
/// Nested message and enum types in `LinuxArtifactSummaryResponse`.
pub mod linux_artifact_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::LinuxArtifactSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginFamilyRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub plugin_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub family: ::prost::alloc::string::String,
    #[prost(uint64, tag = "5")]
    pub offset: u64,
    #[prost(uint32, tag = "6")]
    pub limit: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginModule {
    #[prost(string, tag = "1")]
    pub plugin_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub display_name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub plugin_version: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub evidence_platform: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "5")]
    pub families: ::prost::alloc::vec::Vec<PluginFamilyCount>,
    #[prost(uint64, tag = "6")]
    pub total_count: u64,
    #[prost(string, repeated, tag = "7")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginFamilyCount {
    #[prost(string, tag = "1")]
    pub family: ::prost::alloc::string::String,
    #[prost(uint64, tag = "2")]
    pub count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginFamilyEntries {
    #[prost(string, tag = "1")]
    pub plugin_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub family: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub total_count: u64,
    #[prost(bool, tag = "4")]
    pub truncated: bool,
    #[prost(message, repeated, tag = "5")]
    pub entries: ::prost::alloc::vec::Vec<PluginArtifactEntry>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginArtifactEntry {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub title: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub summary: ::prost::alloc::string::String,
    #[prost(float, optional, tag = "6")]
    pub confidence: ::core::option::Option<f32>,
    #[prost(message, optional, tag = "7")]
    pub attrs: ::core::option::Option<super::super::common::v1::AttributeObject>,
    #[prost(message, optional, tag = "8")]
    pub created_at: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginModules {
    #[prost(message, repeated, tag = "1")]
    pub items: ::prost::alloc::vec::Vec<PluginModule>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginModulesResponse {
    #[prost(oneof = "plugin_modules_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<plugin_modules_response::Result>,
}
/// Nested message and enum types in `PluginModulesResponse`.
pub mod plugin_modules_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::PluginModules),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct PluginFamilyEntriesResponse {
    #[prost(oneof = "plugin_family_entries_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<plugin_family_entries_response::Result>,
}
/// Nested message and enum types in `PluginFamilyEntriesResponse`.
pub mod plugin_family_entries_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::PluginFamilyEntries),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryExtractionSummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(uint64, tag = "2")]
    pub total: u64,
    #[prost(message, repeated, tag = "3")]
    pub values: ::prost::alloc::vec::Vec<RegistryValue>,
    #[prost(message, optional, tag = "4")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "5")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryValue {
    #[prost(string, tag = "1")]
    pub artifact_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub hive_path: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub value_name: ::prost::alloc::string::String,
    #[prost(string, tag = "7")]
    pub value_type: ::prost::alloc::string::String,
    #[prost(string, tag = "8")]
    pub data: ::prost::alloc::string::String,
    #[prost(string, tag = "9")]
    pub parser: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "10")]
    pub created_at: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryHardwareDevice {
    #[prost(string, tag = "1")]
    pub kind: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub device_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "4")]
    pub manufacturer: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(map = "string, string", tag = "5")]
    pub properties:
        ::std::collections::HashMap<::prost::alloc::string::String, ::prost::alloc::string::String>,
    #[prost(string, tag = "6")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub value_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "8")]
    pub source_offset: ::core::option::Option<u32>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SamUserAccount {
    #[prost(string, tag = "1")]
    pub username: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub rid: u32,
    #[prost(string, tag = "3")]
    pub rid_hex: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub sid: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "5")]
    pub groups: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(uint32, tag = "6")]
    pub login_count: u32,
    #[prost(message, optional, tag = "7")]
    pub last_login: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "8")]
    pub account_created: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "9")]
    pub account_status: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "10")]
    pub profile_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "11")]
    pub password_hash: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub password_hash_type: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub password_hint: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "14")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "15")]
    pub hive_path: ::prost::alloc::string::String,
    #[prost(string, tag = "16")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(string, tag = "17")]
    pub parser: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryHiveOverview {
    #[prost(string, tag = "1")]
    pub hive_name: ::prost::alloc::string::String,
    #[prost(enumeration = "ParseStatus", tag = "2")]
    pub status: i32,
    #[prost(uint64, tag = "3")]
    pub key_value_count: u64,
    #[prost(message, optional, tag = "4")]
    pub extracted_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "5")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(bool, tag = "7")]
    pub txlog_merged: bool,
    #[prost(uint32, tag = "8")]
    pub deleted_keys_found: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UserAssistEntry {
    #[prost(string, tag = "1")]
    pub program_path: ::prost::alloc::string::String,
    #[prost(uint32, tag = "2")]
    pub exec_count: u32,
    #[prost(message, optional, tag = "3")]
    pub last_exec_time: ::core::option::Option<EvidenceTime>,
    #[prost(bool, optional, tag = "4")]
    pub is_suspicious: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "5")]
    pub suspicious_reason: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NetworkProfile {
    #[prost(string, tag = "1")]
    pub profile_guid: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub profile_name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub description: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "4")]
    pub date_created: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "5")]
    pub date_last_connected: ::core::option::Option<EvidenceTime>,
    #[prost(uint32, optional, tag = "6")]
    pub name_type: ::core::option::Option<u32>,
    #[prost(bool, tag = "7")]
    pub managed: bool,
    #[prost(string, optional, tag = "8")]
    pub first_network: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub default_gateway_mac_hex: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub dns_suffix: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "11")]
    pub source_key_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryNetworkAdapter {
    #[prost(string, tag = "1")]
    pub guid: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub description: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub mac_address: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub permanent_mac_address: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "6")]
    pub ip_addresses: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "7")]
    pub subnet_masks: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "8")]
    pub gateways: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "9")]
    pub dhcp_enabled: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "10")]
    pub dhcp_server: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "11")]
    pub dns_servers: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "12")]
    pub pnp_instance_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub service_name: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InstalledSoftware {
    #[prost(string, tag = "1")]
    pub display_name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub version: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "3")]
    pub publisher: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "4")]
    pub install_date: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "5")]
    pub estimated_size: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "6")]
    pub is_suspicious: ::core::option::Option<bool>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UsbDeviceHistory {
    #[prost(string, tag = "1")]
    pub device_name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub serial_number: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "3")]
    pub first_connect: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "4")]
    pub last_connect: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "5")]
    pub volume_label: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub drive_letter: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub file_system: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub capacity: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "9")]
    pub is_suspicious: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "10")]
    pub suspicious_reason: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MountedDevice {
    #[prost(string, tag = "1")]
    pub device_name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub drive_letter: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub volume_guid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub disk_signature_hex: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub target_name: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SystemService {
    #[prost(string, tag = "1")]
    pub service_name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub display_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub image_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub service_dll: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub service_type: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub start_type: ::prost::alloc::string::String,
    #[prost(bool, tag = "7")]
    pub delayed_auto_start: bool,
    #[prost(uint32, optional, tag = "8")]
    pub error_control: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "9")]
    pub group: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub object_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "11")]
    pub depend_on_service: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "12")]
    pub depend_on_group: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "13")]
    pub failure_command: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "14")]
    pub required_privileges: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, tag = "15")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "16")]
    pub key_last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ShutdownTime {
    #[prost(string, tag = "1")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub shutdown_time: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ShimCacheEntry {
    #[prost(string, tag = "1")]
    pub path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "2")]
    pub last_modified: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "3")]
    pub source_key_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct WinlogonConfig {
    #[prost(string, optional, tag = "1")]
    pub shell: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub userinit: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub notify: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub auto_admin_logon: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub default_domain_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub default_user_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "7")]
    pub key_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AppCompatLayer {
    #[prost(string, tag = "1")]
    pub executable_path: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub layer_string: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_hive_path: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LsaPackage {
    #[prost(string, tag = "1")]
    pub control_set: ::prost::alloc::string::String,
    #[prost(string, repeated, tag = "2")]
    pub authentication_packages: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "3")]
    pub notification_packages: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "4")]
    pub security_packages: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SecurityPolicy {
    #[prost(string, optional, tag = "1")]
    pub domain_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub account_domain_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub machine_sid: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub audit_policy_hex: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "5")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "6")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LsaSecret {
    #[prost(string, tag = "1")]
    pub secret_name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub version: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub encrypted_blob_hex: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CachedCredential {
    #[prost(string, tag = "1")]
    pub entry_name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub encrypted_blob_hex: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct OpenSaveMruEntry {
    #[prost(string, tag = "1")]
    pub extension: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub value_name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub file_name: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub raw_pidl_hex: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "6")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct LastVisitedMruEntry {
    #[prost(string, tag = "1")]
    pub value_name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub raw_pidl_hex: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunMruEntry {
    #[prost(string, tag = "1")]
    pub value_name: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub command: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ShellbagEntry {
    #[prost(string, tag = "1")]
    pub path: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub raw_pidl_hex: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "3")]
    pub node_slot: ::core::option::Option<u32>,
    #[prost(string, tag = "4")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "5")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct MuiCacheEntry {
    #[prost(string, tag = "1")]
    pub program_path: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub friendly_name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source_key_path: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub last_write: ::core::option::Option<EvidenceTime>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AmcacheApplication {
    #[prost(string, optional, tag = "1")]
    pub program_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub publisher: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "5")]
    pub install_date: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "6")]
    pub source: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub os_version_at_install_time: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "8")]
    pub registry_key_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AmcacheApplicationFile {
    #[prost(string, optional, tag = "1")]
    pub program_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub lower_case_long_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub long_path_hash: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint64, optional, tag = "4")]
    pub file_size: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "5")]
    pub product_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub company_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub file_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "8")]
    pub is_pe_file: ::core::option::Option<bool>,
    #[prost(message, optional, tag = "9")]
    pub link_date: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "10")]
    pub registry_key_path: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryRunKey {
    #[prost(string, tag = "1")]
    pub key_path: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub value_name: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub command: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "4")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "5")]
    pub scope: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryStructuredSummary {
    #[prost(message, repeated, tag = "1")]
    pub hive_overviews: ::prost::alloc::vec::Vec<RegistryHiveOverview>,
    #[prost(message, repeated, tag = "2")]
    pub hardware_devices: ::prost::alloc::vec::Vec<RegistryHardwareDevice>,
    #[prost(message, repeated, tag = "3")]
    pub sam_users: ::prost::alloc::vec::Vec<SamUserAccount>,
    #[prost(message, repeated, tag = "4")]
    pub user_assist_entries: ::prost::alloc::vec::Vec<UserAssistEntry>,
    #[prost(message, repeated, tag = "5")]
    pub network_adapters: ::prost::alloc::vec::Vec<RegistryNetworkAdapter>,
    #[prost(message, repeated, tag = "6")]
    pub network_profiles: ::prost::alloc::vec::Vec<NetworkProfile>,
    #[prost(message, repeated, tag = "7")]
    pub installed_software: ::prost::alloc::vec::Vec<InstalledSoftware>,
    #[prost(message, repeated, tag = "8")]
    pub usb_devices: ::prost::alloc::vec::Vec<UsbDeviceHistory>,
    #[prost(message, repeated, tag = "9")]
    pub mounted_devices: ::prost::alloc::vec::Vec<MountedDevice>,
    #[prost(message, repeated, tag = "10")]
    pub system_services: ::prost::alloc::vec::Vec<SystemService>,
    #[prost(message, repeated, tag = "11")]
    pub shutdown_times: ::prost::alloc::vec::Vec<ShutdownTime>,
    #[prost(message, repeated, tag = "12")]
    pub shimcache_entries: ::prost::alloc::vec::Vec<ShimCacheEntry>,
    #[prost(message, repeated, tag = "13")]
    pub run_keys: ::prost::alloc::vec::Vec<RegistryRunKey>,
    #[prost(message, repeated, tag = "14")]
    pub open_save_mru: ::prost::alloc::vec::Vec<OpenSaveMruEntry>,
    #[prost(message, repeated, tag = "15")]
    pub last_visited_mru: ::prost::alloc::vec::Vec<LastVisitedMruEntry>,
    #[prost(message, repeated, tag = "16")]
    pub run_mru: ::prost::alloc::vec::Vec<RunMruEntry>,
    #[prost(message, repeated, tag = "17")]
    pub shellbag_entries: ::prost::alloc::vec::Vec<ShellbagEntry>,
    #[prost(message, repeated, tag = "18")]
    pub muicache_entries: ::prost::alloc::vec::Vec<MuiCacheEntry>,
    #[prost(message, repeated, tag = "19")]
    pub amcache_applications: ::prost::alloc::vec::Vec<AmcacheApplication>,
    #[prost(message, repeated, tag = "20")]
    pub amcache_application_files: ::prost::alloc::vec::Vec<AmcacheApplicationFile>,
    #[prost(message, optional, tag = "21")]
    pub winlogon_config: ::core::option::Option<WinlogonConfig>,
    #[prost(message, repeated, tag = "22")]
    pub lsa_packages: ::prost::alloc::vec::Vec<LsaPackage>,
    #[prost(message, repeated, tag = "23")]
    pub appcompat_layers: ::prost::alloc::vec::Vec<AppCompatLayer>,
    #[prost(message, repeated, tag = "24")]
    pub security_policies: ::prost::alloc::vec::Vec<SecurityPolicy>,
    #[prost(message, repeated, tag = "25")]
    pub lsa_secrets: ::prost::alloc::vec::Vec<LsaSecret>,
    #[prost(message, repeated, tag = "26")]
    pub cached_credentials: ::prost::alloc::vec::Vec<CachedCredential>,
    #[prost(enumeration = "ParseStatus", tag = "27")]
    pub status: i32,
    #[prost(message, optional, tag = "28")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "29")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryExtractionSummaryResponse {
    #[prost(oneof = "registry_extraction_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<registry_extraction_summary_response::Result>,
}
/// Nested message and enum types in `RegistryExtractionSummaryResponse`.
pub mod registry_extraction_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RegistryExtractionSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RegistryStructuredSummaryResponse {
    #[prost(oneof = "registry_structured_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<registry_structured_summary_response::Result>,
}
/// Nested message and enum types in `RegistryStructuredSummaryResponse`.
pub mod registry_structured_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RegistryStructuredSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SystemInfo {
    #[prost(string, optional, tag = "1")]
    pub computer_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "2")]
    pub os_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub build_number: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "4")]
    pub install_date: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "5")]
    pub registered_owner: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub organization: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub product_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "8")]
    pub network_adapters: ::prost::alloc::vec::Vec<NetworkAdapter>,
    #[prost(message, repeated, tag = "9")]
    pub boot_history: ::prost::alloc::vec::Vec<BootRecord>,
    #[prost(string, optional, tag = "10")]
    pub timezone: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "11")]
    pub shutdown_time: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "12")]
    pub language: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "ParseStatus", tag = "13")]
    pub status: i32,
    #[prost(string, repeated, tag = "14")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "15")]
    pub provenance: ::prost::alloc::vec::Vec<Provenance>,
    #[prost(message, repeated, tag = "16")]
    pub field_provenance: ::prost::alloc::vec::Vec<FieldProvenance>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NetworkAdapter {
    #[prost(string, tag = "1")]
    pub name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub mac_address: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "3")]
    pub ip_addresses: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "4")]
    pub dhcp_enabled: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "5")]
    pub dhcp_server: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct BootRecord {
    #[prost(message, optional, tag = "1")]
    pub timestamp: ::core::option::Option<EvidenceTime>,
    #[prost(string, tag = "2")]
    pub boot_type: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub source: ::prost::alloc::string::String,
    #[prost(uint32, optional, tag = "4")]
    pub event_id: ::core::option::Option<u32>,
    #[prost(uint64, optional, tag = "5")]
    pub record_id: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "6")]
    pub note: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(map = "string, string", tag = "7")]
    pub details:
        ::std::collections::HashMap<::prost::alloc::string::String, ::prost::alloc::string::String>,
    #[prost(message, optional, tag = "8")]
    pub provenance: ::core::option::Option<Provenance>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SystemInfoResponse {
    #[prost(oneof = "system_info_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<system_info_response::Result>,
}
/// Nested message and enum types in `SystemInfoResponse`.
pub mod system_info_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::SystemInfo),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AndroidDeviceInfo {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(string, optional, tag = "2")]
    pub model: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub manufacturer: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "4")]
    pub android_version: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "5")]
    pub sdk_int: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "6")]
    pub build_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "7")]
    pub build_fingerprint: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "8")]
    pub serial_number: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "9")]
    pub android_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub imei: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "11")]
    pub facts: ::prost::alloc::vec::Vec<AndroidDeviceFact>,
    #[prost(string, repeated, tag = "12")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AndroidDeviceFact {
    #[prost(string, tag = "1")]
    pub field: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub value: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub confidence: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub source_file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub parser: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "7")]
    pub warning: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AndroidPackage {
    #[prost(string, tag = "1")]
    pub package_name: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub app_name: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "3")]
    pub version_code: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "4")]
    pub install_time: ::core::option::Option<EvidenceTime>,
    #[prost(message, optional, tag = "5")]
    pub update_time: ::core::option::Option<EvidenceTime>,
    #[prost(string, optional, tag = "6")]
    pub installer: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(uint32, optional, tag = "7")]
    pub uid: ::core::option::Option<u32>,
    #[prost(uint32, optional, tag = "8")]
    pub user_id: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "9")]
    pub user_state: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "10")]
    pub code_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "11")]
    pub source_file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "12")]
    pub source_path: ::prost::alloc::string::String,
    #[prost(string, tag = "13")]
    pub parser: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "14")]
    pub icon_data_url: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, optional, tag = "15")]
    pub warning: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AndroidPackageSummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(uint64, tag = "2")]
    pub total_count: u64,
    #[prost(uint64, tag = "3")]
    pub page_total: u64,
    #[prost(message, repeated, tag = "4")]
    pub packages: ::prost::alloc::vec::Vec<AndroidPackage>,
    #[prost(string, repeated, tag = "5")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AndroidDeviceInfoResponse {
    #[prost(oneof = "android_device_info_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<android_device_info_response::Result>,
}
/// Nested message and enum types in `AndroidDeviceInfoResponse`.
pub mod android_device_info_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::AndroidDeviceInfo),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AndroidPackageSummaryResponse {
    #[prost(oneof = "android_package_summary_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<android_package_summary_response::Result>,
}
/// Nested message and enum types in `AndroidPackageSummaryResponse`.
pub mod android_package_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::AndroidPackageSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceSource {
    #[prost(string, tag = "1")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub path: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub size: u64,
    #[prost(string, tag = "4")]
    pub evidence_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub parser: ::prost::alloc::string::String,
    #[prost(enumeration = "ParseStatus", tag = "6")]
    pub status: i32,
    #[prost(uint64, tag = "7")]
    pub artifact_count: u64,
    #[prost(string, repeated, tag = "8")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceCategory {
    #[prost(string, tag = "1")]
    pub category: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub display_name: ::prost::alloc::string::String,
    #[prost(enumeration = "ParseStatus", tag = "3")]
    pub status: i32,
    #[prost(uint64, tag = "4")]
    pub file_count: u64,
    #[prost(uint64, tag = "5")]
    pub total_size: u64,
    #[prost(uint64, tag = "6")]
    pub artifact_count: u64,
    #[prost(float, tag = "7")]
    pub confidence: f32,
    #[prost(message, repeated, tag = "8")]
    pub sources: ::prost::alloc::vec::Vec<EvidenceSource>,
    #[prost(string, repeated, tag = "9")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, repeated, tag = "10")]
    pub provenance: ::prost::alloc::vec::Vec<Provenance>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceClassificationTotals {
    #[prost(uint64, tag = "1")]
    pub category_count: u64,
    #[prost(uint64, tag = "2")]
    pub candidate_file_count: u64,
    #[prost(uint64, tag = "3")]
    pub total_size: u64,
    #[prost(uint64, tag = "4")]
    pub artifact_count: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceClassificationSummary {
    #[prost(enumeration = "ParseStatus", tag = "1")]
    pub status: i32,
    #[prost(message, repeated, tag = "2")]
    pub categories: ::prost::alloc::vec::Vec<EvidenceCategory>,
    #[prost(message, optional, tag = "3")]
    pub totals: ::core::option::Option<EvidenceClassificationTotals>,
    #[prost(message, optional, tag = "4")]
    pub generated_at: ::core::option::Option<EvidenceTime>,
    #[prost(string, repeated, tag = "5")]
    pub warnings: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceClassificationSummaryResponse {
    #[prost(
        oneof = "evidence_classification_summary_response::Result",
        tags = "1, 2"
    )]
    pub result: ::core::option::Option<evidence_classification_summary_response::Result>,
}
/// Nested message and enum types in `EvidenceClassificationSummaryResponse`.
pub mod evidence_classification_summary_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EvidenceClassificationSummary),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
