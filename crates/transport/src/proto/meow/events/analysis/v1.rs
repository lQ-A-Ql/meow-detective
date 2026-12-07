// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AnalysisWorkProgress {
    #[prost(enumeration = "AnalysisWorkStage", tag = "1")]
    pub stage: i32,
    #[prost(uint64, tag = "2")]
    pub elapsed_ms: u64,
    #[prost(uint64, tag = "3")]
    pub records: u64,
    #[prost(uint64, tag = "4")]
    pub bytes: u64,
    #[prost(bool, tag = "5")]
    pub complete: bool,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct AnalysisExtractionProgress {
    #[prost(string, tag = "1")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub data_source_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub category: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub label: ::prost::alloc::string::String,
    #[prost(enumeration = "AnalysisExtractionPhase", tag = "6")]
    pub phase: i32,
    #[prost(uint64, tag = "7")]
    pub total_candidates: u64,
    #[prost(uint64, tag = "8")]
    pub processed_candidates: u64,
    #[prost(uint64, tag = "9")]
    pub structured_candidates: u64,
    #[prost(uint64, tag = "10")]
    pub unsupported_candidates: u64,
    #[prost(uint64, tag = "11")]
    pub text_fallback_candidates: u64,
    #[prost(uint64, tag = "12")]
    pub warning_candidates: u64,
    #[prost(uint64, tag = "13")]
    pub checkpoint_hit_count: u64,
    #[prost(uint64, tag = "14")]
    pub artifact_count: u64,
    #[prost(uint64, tag = "15")]
    pub timeline_event_count: u64,
    #[prost(string, optional, tag = "16")]
    pub current_path: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "17")]
    pub detail: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "18")]
    pub work: ::core::option::Option<AnalysisWorkProgress>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct FileExtractionProgress {
    #[prost(string, tag = "1")]
    pub operation_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub file_id: ::prost::alloc::string::String,
    #[prost(enumeration = "FileExtractionPhase", tag = "3")]
    pub phase: i32,
    #[prost(uint64, tag = "4")]
    pub bytes_written: u64,
    #[prost(uint64, optional, tag = "5")]
    pub total_bytes: ::core::option::Option<u64>,
    #[prost(uint32, optional, tag = "6")]
    pub percent: ::core::option::Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum AnalysisExtractionPhase {
    Unspecified = 0,
    Discovering = 1,
    Preparing = 2,
    Extracting = 3,
    Persisting = 4,
    Completed = 5,
    Failed = 6,
}
impl AnalysisExtractionPhase {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            AnalysisExtractionPhase::Unspecified => "ANALYSIS_EXTRACTION_PHASE_UNSPECIFIED",
            AnalysisExtractionPhase::Discovering => "ANALYSIS_EXTRACTION_PHASE_DISCOVERING",
            AnalysisExtractionPhase::Preparing => "ANALYSIS_EXTRACTION_PHASE_PREPARING",
            AnalysisExtractionPhase::Extracting => "ANALYSIS_EXTRACTION_PHASE_EXTRACTING",
            AnalysisExtractionPhase::Persisting => "ANALYSIS_EXTRACTION_PHASE_PERSISTING",
            AnalysisExtractionPhase::Completed => "ANALYSIS_EXTRACTION_PHASE_COMPLETED",
            AnalysisExtractionPhase::Failed => "ANALYSIS_EXTRACTION_PHASE_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ANALYSIS_EXTRACTION_PHASE_UNSPECIFIED" => Some(Self::Unspecified),
            "ANALYSIS_EXTRACTION_PHASE_DISCOVERING" => Some(Self::Discovering),
            "ANALYSIS_EXTRACTION_PHASE_PREPARING" => Some(Self::Preparing),
            "ANALYSIS_EXTRACTION_PHASE_EXTRACTING" => Some(Self::Extracting),
            "ANALYSIS_EXTRACTION_PHASE_PERSISTING" => Some(Self::Persisting),
            "ANALYSIS_EXTRACTION_PHASE_COMPLETED" => Some(Self::Completed),
            "ANALYSIS_EXTRACTION_PHASE_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum AnalysisWorkStage {
    Unspecified = 0,
    Admission = 1,
    Discovery = 2,
    CheckpointValidation = 3,
    RegistryPreload = 4,
    BrowserPreload = 5,
    SystemdPreload = 6,
    TimezonePreload = 7,
    GenerationVerify = 8,
    GenerationClone = 9,
    ReplacementDelete = 10,
    Processing = 11,
    CountRebuild = 12,
    GenerationSeal = 13,
    Publication = 14,
    ResultBuilding = 15,
    Audit = 16,
    LocatorFlush = 17,
    Completion = 18,
}
impl AnalysisWorkStage {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            AnalysisWorkStage::Unspecified => "ANALYSIS_WORK_STAGE_UNSPECIFIED",
            AnalysisWorkStage::Admission => "ANALYSIS_WORK_STAGE_ADMISSION",
            AnalysisWorkStage::Discovery => "ANALYSIS_WORK_STAGE_DISCOVERY",
            AnalysisWorkStage::CheckpointValidation => "ANALYSIS_WORK_STAGE_CHECKPOINT_VALIDATION",
            AnalysisWorkStage::RegistryPreload => "ANALYSIS_WORK_STAGE_REGISTRY_PRELOAD",
            AnalysisWorkStage::BrowserPreload => "ANALYSIS_WORK_STAGE_BROWSER_PRELOAD",
            AnalysisWorkStage::SystemdPreload => "ANALYSIS_WORK_STAGE_SYSTEMD_PRELOAD",
            AnalysisWorkStage::TimezonePreload => "ANALYSIS_WORK_STAGE_TIMEZONE_PRELOAD",
            AnalysisWorkStage::GenerationVerify => "ANALYSIS_WORK_STAGE_GENERATION_VERIFY",
            AnalysisWorkStage::GenerationClone => "ANALYSIS_WORK_STAGE_GENERATION_CLONE",
            AnalysisWorkStage::ReplacementDelete => "ANALYSIS_WORK_STAGE_REPLACEMENT_DELETE",
            AnalysisWorkStage::Processing => "ANALYSIS_WORK_STAGE_PROCESSING",
            AnalysisWorkStage::CountRebuild => "ANALYSIS_WORK_STAGE_COUNT_REBUILD",
            AnalysisWorkStage::GenerationSeal => "ANALYSIS_WORK_STAGE_GENERATION_SEAL",
            AnalysisWorkStage::Publication => "ANALYSIS_WORK_STAGE_PUBLICATION",
            AnalysisWorkStage::ResultBuilding => "ANALYSIS_WORK_STAGE_RESULT_BUILDING",
            AnalysisWorkStage::Audit => "ANALYSIS_WORK_STAGE_AUDIT",
            AnalysisWorkStage::LocatorFlush => "ANALYSIS_WORK_STAGE_LOCATOR_FLUSH",
            AnalysisWorkStage::Completion => "ANALYSIS_WORK_STAGE_COMPLETION",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "ANALYSIS_WORK_STAGE_UNSPECIFIED" => Some(Self::Unspecified),
            "ANALYSIS_WORK_STAGE_ADMISSION" => Some(Self::Admission),
            "ANALYSIS_WORK_STAGE_DISCOVERY" => Some(Self::Discovery),
            "ANALYSIS_WORK_STAGE_CHECKPOINT_VALIDATION" => Some(Self::CheckpointValidation),
            "ANALYSIS_WORK_STAGE_REGISTRY_PRELOAD" => Some(Self::RegistryPreload),
            "ANALYSIS_WORK_STAGE_BROWSER_PRELOAD" => Some(Self::BrowserPreload),
            "ANALYSIS_WORK_STAGE_SYSTEMD_PRELOAD" => Some(Self::SystemdPreload),
            "ANALYSIS_WORK_STAGE_TIMEZONE_PRELOAD" => Some(Self::TimezonePreload),
            "ANALYSIS_WORK_STAGE_GENERATION_VERIFY" => Some(Self::GenerationVerify),
            "ANALYSIS_WORK_STAGE_GENERATION_CLONE" => Some(Self::GenerationClone),
            "ANALYSIS_WORK_STAGE_REPLACEMENT_DELETE" => Some(Self::ReplacementDelete),
            "ANALYSIS_WORK_STAGE_PROCESSING" => Some(Self::Processing),
            "ANALYSIS_WORK_STAGE_COUNT_REBUILD" => Some(Self::CountRebuild),
            "ANALYSIS_WORK_STAGE_GENERATION_SEAL" => Some(Self::GenerationSeal),
            "ANALYSIS_WORK_STAGE_PUBLICATION" => Some(Self::Publication),
            "ANALYSIS_WORK_STAGE_RESULT_BUILDING" => Some(Self::ResultBuilding),
            "ANALYSIS_WORK_STAGE_AUDIT" => Some(Self::Audit),
            "ANALYSIS_WORK_STAGE_LOCATOR_FLUSH" => Some(Self::LocatorFlush),
            "ANALYSIS_WORK_STAGE_COMPLETION" => Some(Self::Completion),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, ::prost::Enumeration)]
#[repr(i32)]
pub enum FileExtractionPhase {
    Unspecified = 0,
    Preparing = 1,
    Copying = 2,
    Finalizing = 3,
    Completed = 4,
    CompletedWithWarning = 5,
    Failed = 6,
}
impl FileExtractionPhase {
    /// String value of the enum field names used in the ProtoBuf definition.
    ///
    /// The values are not transformed in any way and thus are considered stable
    /// (if the ProtoBuf definition does not change) and safe for programmatic use.
    pub fn as_str_name(&self) -> &'static str {
        match self {
            FileExtractionPhase::Unspecified => "FILE_EXTRACTION_PHASE_UNSPECIFIED",
            FileExtractionPhase::Preparing => "FILE_EXTRACTION_PHASE_PREPARING",
            FileExtractionPhase::Copying => "FILE_EXTRACTION_PHASE_COPYING",
            FileExtractionPhase::Finalizing => "FILE_EXTRACTION_PHASE_FINALIZING",
            FileExtractionPhase::Completed => "FILE_EXTRACTION_PHASE_COMPLETED",
            FileExtractionPhase::CompletedWithWarning => {
                "FILE_EXTRACTION_PHASE_COMPLETED_WITH_WARNING"
            }
            FileExtractionPhase::Failed => "FILE_EXTRACTION_PHASE_FAILED",
        }
    }
    /// Creates an enum from field names used in the ProtoBuf definition.
    pub fn from_str_name(value: &str) -> ::core::option::Option<Self> {
        match value {
            "FILE_EXTRACTION_PHASE_UNSPECIFIED" => Some(Self::Unspecified),
            "FILE_EXTRACTION_PHASE_PREPARING" => Some(Self::Preparing),
            "FILE_EXTRACTION_PHASE_COPYING" => Some(Self::Copying),
            "FILE_EXTRACTION_PHASE_FINALIZING" => Some(Self::Finalizing),
            "FILE_EXTRACTION_PHASE_COMPLETED" => Some(Self::Completed),
            "FILE_EXTRACTION_PHASE_COMPLETED_WITH_WARNING" => Some(Self::CompletedWithWarning),
            "FILE_EXTRACTION_PHASE_FAILED" => Some(Self::Failed),
            _ => None,
        }
    }
}
// @@protoc_insertion_point(module)
