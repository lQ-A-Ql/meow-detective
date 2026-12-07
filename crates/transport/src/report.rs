use domain::report::{
    ExportReportRequest, ReportDocument, ReportEntity, ReportFormat, ReportHistoryItem,
    ReportScope, ReportSection, ReportSourceSummary, ReportStatus, SaveReportRequest,
};
use prost::Message;

use crate::{proto::meow::report::v1 as wire, CommandError};

pub fn analysis_request_schema() -> serde_json::Value {
    crate::mcp_files::schema(include_str!(
        "../schema/meow/report/v1/report.GetAnalysisReportRequest.schema.json"
    ))
}

pub fn document_schema() -> serde_json::Value {
    crate::mcp_files::schema(include_str!(
        "../schema/meow/report/v1/report.ReportDocument.schema.json"
    ))
}

pub fn export_request(
    value: wire::ExportReportRequest,
) -> Result<ExportReportRequest, CommandError> {
    if value.case_id.trim().is_empty() {
        return Err(CommandError::invalid_input("caseId is required"));
    }
    let scope = value
        .scope
        .ok_or_else(|| CommandError::invalid_input("report scope is required"))?;
    let format = format_from_proto(value.format)?;
    Ok(ExportReportRequest {
        case_id: value.case_id,
        format,
        scope: ReportScope {
            operating_system: scope.operating_system,
            hardware: scope.hardware,
            browsers: scope.browsers,
            email: scope.email,
        },
        data_source_id: value.data_source_id,
        analysis_receipts: value
            .analysis_receipts
            .into_iter()
            .map(crate::receipt_reference::from_proto)
            .collect::<Result<_, _>>()?,
    })
}

pub fn save_request(value: wire::SaveReportRequest) -> Result<SaveReportRequest, CommandError> {
    if value.case_id.trim().is_empty()
        || value.report_id.trim().is_empty()
        || value.destination.trim().is_empty()
    {
        return Err(CommandError::invalid_input(
            "report save identifiers are required",
        ));
    }
    Ok(SaveReportRequest {
        case_id: value.case_id,
        report_id: value.report_id,
        destination: value.destination,
        overwrite: value.overwrite,
    })
}

pub fn history_response(result: Result<Vec<ReportHistoryItem>, CommandError>) -> Vec<u8> {
    use wire::get_report_history_response::Result;
    wire::GetReportHistoryResponse {
        result: Some(match result {
            Ok(items) => Result::Value(wire::ReportHistory {
                items: items.into_iter().map(history_item).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn export_response(result: Result<ReportHistoryItem, CommandError>) -> Vec<u8> {
    use wire::export_report_response::Result;
    wire::ExportReportResponse {
        result: Some(match result {
            Ok(item) => Result::Value(history_item(item)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn save_response(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::save_report_response::Result;
    wire::SaveReportResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::SaveReportResult {}),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn format_to_proto(value: ReportFormat) -> wire::ReportFormat {
    match value {
        ReportFormat::Html => wire::ReportFormat::Html,
        ReportFormat::Csv => wire::ReportFormat::Csv,
        ReportFormat::Json => wire::ReportFormat::Json,
        ReportFormat::Markdown => wire::ReportFormat::Markdown,
    }
}

pub fn format_from_proto(value: i32) -> Result<ReportFormat, CommandError> {
    match wire::ReportFormat::try_from(value) {
        Ok(wire::ReportFormat::Html) => Ok(ReportFormat::Html),
        Ok(wire::ReportFormat::Csv) => Ok(ReportFormat::Csv),
        Ok(wire::ReportFormat::Json) => Ok(ReportFormat::Json),
        Ok(wire::ReportFormat::Markdown) => Ok(ReportFormat::Markdown),
        _ => Err(CommandError::invalid_input("report format is invalid")),
    }
}

pub fn status_to_proto(value: ReportStatus) -> wire::ReportStatus {
    match value {
        ReportStatus::Running => wire::ReportStatus::Running,
        ReportStatus::Completed => wire::ReportStatus::Completed,
        ReportStatus::Failed => wire::ReportStatus::Failed,
        ReportStatus::Cancelled => wire::ReportStatus::Cancelled,
    }
}

pub fn status_from_proto(value: i32) -> Result<ReportStatus, CommandError> {
    match wire::ReportStatus::try_from(value) {
        Ok(wire::ReportStatus::Running) => Ok(ReportStatus::Running),
        Ok(wire::ReportStatus::Completed) => Ok(ReportStatus::Completed),
        Ok(wire::ReportStatus::Failed) => Ok(ReportStatus::Failed),
        Ok(wire::ReportStatus::Cancelled) => Ok(ReportStatus::Cancelled),
        _ => Err(CommandError::invalid_input("report status is invalid")),
    }
}

fn scope(value: ReportScope) -> wire::ReportScope {
    wire::ReportScope {
        operating_system: value.operating_system,
        hardware: value.hardware,
        browsers: value.browsers,
        email: value.email,
    }
}

fn request(value: ExportReportRequest) -> wire::ExportReportRequest {
    wire::ExportReportRequest {
        case_id: value.case_id,
        format: format_to_proto(value.format) as i32,
        scope: Some(scope(value.scope)),
        data_source_id: value.data_source_id,
        analysis_receipts: value
            .analysis_receipts
            .iter()
            .map(crate::receipt_reference::to_proto)
            .collect(),
    }
}

pub fn history_item(value: ReportHistoryItem) -> wire::ReportHistoryItem {
    wire::ReportHistoryItem {
        id: value.id,
        file_name: value.file_name,
        created_by: value.created_by,
        created_at: value.created_at,
        status: status_to_proto(value.status) as i32,
        progress: value.progress,
        request: Some(request(value.request)),
        error_code: value.error_code,
        error_message: value.error_message,
        file_size: value.file_size,
        sha256: value.sha256,
    }
}

fn entity(value: ReportEntity) -> wire::ReportEntity {
    wire::ReportEntity {
        identity: value.identity,
        fields: value.fields.into_iter().collect(),
        counts: value.counts.into_iter().collect(),
    }
}

fn section(value: ReportSection) -> wire::ReportSection {
    wire::ReportSection {
        record_count: value.record_count,
        partial: value.partial,
        entities: value.entities.into_iter().map(entity).collect(),
        counts: value.counts.into_iter().collect(),
    }
}

fn summary(value: ReportSourceSummary) -> wire::ReportSourceSummary {
    wire::ReportSourceSummary {
        operating_system: Some(section(value.operating_system)),
        hardware: Some(section(value.hardware)),
        browsers: Some(section(value.browsers)),
        email: Some(section(value.email)),
    }
}

pub fn document(value: ReportDocument) -> wire::ReportDocument {
    wire::ReportDocument {
        case_id: value.case_id,
        case_name: value.case_name,
        case_number: value.case_number,
        examiner: value.examiner,
        generated_at: value.generated_at,
        scope: Some(scope(value.scope)),
        sources: value
            .sources
            .into_iter()
            .map(|source| wire::ReportSource {
                data_source_id: source.data_source_id,
                name: source.name,
                platform: source.platform,
                generation: source.generation,
                analysis_receipt: Some(crate::receipt_reference::to_proto(
                    &source.analysis_receipt,
                )),
                result_sha256: source.result_sha256,
                result_manifest_sha256: source.result_manifest_sha256,
                hash_status: source.hash_status,
                summary_available: source.summary_available,
                summary: Some(summary(source.summary)),
            })
            .collect(),
    }
}
