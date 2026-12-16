use super::{McpHostQueryContext, McpHostServiceError};

pub fn read_analysis_report(
    context: &McpHostQueryContext<'_>,
    data_source_id: &str,
    analysis_receipts: Vec<domain::evidence_lineage::ReceiptRef>,
) -> Result<domain::report::ReportDocument, McpHostServiceError> {
    let request = domain::report::ExportReportRequest {
        case_id: context.case_meta.id.0.clone(),
        format: domain::report::ReportFormat::Json,
        scope: Default::default(),
        data_source_id: Some(data_source_id.into()),
        analysis_receipts,
    };
    let document = app_services::investigation::read_report_document_for_case(
        &app_services::investigation::ReportReadContext {
            connection: context.connection,
            case: context.case_meta,
            case_root: context.case_root,
            request: &request,
            cancel: &std::sync::atomic::AtomicBool::new(false),
        },
    )
    .map_err(|error| McpHostServiceError::SourceRead {
        data_source_id: data_source_id.into(),
        source: Box::new(McpHostServiceError::Report(error)),
    })?;
    Ok(document)
}
