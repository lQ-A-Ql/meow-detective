use domain::analysis_query::{
    AnalysisFieldProvenanceDto, AnalysisParseStatusDto, AnalysisProvenanceDto,
};
use domain::FileEntry;

pub(crate) const REGISTRY_SYSTEM_PARSER: &str = "registry.system";
pub(crate) const REGISTRY_SOFTWARE_PARSER: &str = "registry.software";
pub(crate) const EVTX_BOOT_SHUTDOWN_PARSER: &str = "evtx.boot_shutdown";

pub(crate) fn registry_field_provenance(
    field: &str,
    parsed: artifacts_windows::ParsedRegistryField,
) -> AnalysisFieldProvenanceDto {
    AnalysisFieldProvenanceDto {
        field: field.to_string(),
        value_name: parsed.value_name,
        key_path: parsed.key_path,
        hive_path: parsed.hive_path,
        parser: parsed.parser,
    }
}

pub(crate) fn entry_provenance(
    entry: &FileEntry,
    parser: &str,
    parsed_at: &str,
    status: AnalysisParseStatusDto,
    warnings: Vec<String>,
) -> AnalysisProvenanceDto {
    AnalysisProvenanceDto {
        data_source_id: entry.data_source_id.0.clone(),
        artifact_path: entry.path.clone(),
        parser: parser.to_string(),
        parsed_at: parsed_at.to_string(),
        status,
        warnings,
    }
}

pub(crate) fn unknown_provenance(
    parser: &str,
    parsed_at: &str,
    status: AnalysisParseStatusDto,
    warnings: Vec<String>,
) -> AnalysisProvenanceDto {
    AnalysisProvenanceDto {
        data_source_id: String::new(),
        artifact_path: String::new(),
        parser: parser.to_string(),
        parsed_at: parsed_at.to_string(),
        status,
        warnings,
    }
}
