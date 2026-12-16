use app_services::investigation as report;
use app_services::investigation::ReportExportContext;
use domain::{
    report::{ExportReportRequest, ReportFormat, ReportScope, ReportStatus, SaveReportRequest},
    DataSourceId,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use source_kernel::source_db::ActiveCase;
use std::{path::Path, sync::atomic::AtomicBool};

pub fn run(active: &ActiveCase, source: &DataSourceId, output: &Path) -> Value {
    eprintln!("REAL_SAMPLE_LIFECYCLE exporting_reports");
    let mut connection = active.write_session().unwrap();
    let receipt = analysis_core::analysis_service::current_artifacts_receipt(
        &*connection,
        &active.meta.id,
        source,
    )
    .unwrap();
    let mut exported = Vec::new();
    for format in [
        ReportFormat::Html,
        ReportFormat::Csv,
        ReportFormat::Json,
        ReportFormat::Markdown,
    ] {
        let request = ExportReportRequest {
            case_id: active.meta.id.0.clone(),
            format,
            scope: ReportScope::default(),
            data_source_id: Some(source.0.clone()),
            analysis_receipts: vec![receipt.clone()],
        };
        let report = report::export_report_for_case(ReportExportContext {
            connection: &mut connection,
            case: &active.meta,
            case_root: &active.case_root,
            request: &request,
            cancel: &AtomicBool::new(false),
        })
        .unwrap();
        assert_eq!(report.status, ReportStatus::Completed);
        let destination = output.join(format!("saved-report.{}", format.extension()));
        let save = SaveReportRequest {
            case_id: active.meta.id.0.clone(),
            report_id: report.id.clone(),
            destination: destination.to_str().unwrap().into(),
            overwrite: false,
        };
        report::save_report_for_case(&*connection, &active.case_root, &save).unwrap();
        let bytes = std::fs::read(&destination).unwrap();
        assert!(!bytes.is_empty());
        assert_eq!(report.file_size, Some(bytes.len() as u64));
        assert_eq!(report.sha256, Some(hex::encode(Sha256::digest(&bytes))));
        assert!(report::save_report_for_case(&*connection, &active.case_root, &save).is_err());
        exported.push(json!({"destination":destination,"report":report}));
    }
    json!(exported)
}
