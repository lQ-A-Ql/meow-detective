use super::digest_writer::DigestWriter;
use super::{ReportError, ReportExportContext, ReportReadContext};
use domain::report::ReportHistoryItem;
use persistence_sqlite::repositories::ReportRecord;
use persistence_sqlite::repositories::ReportRepo;
use persistence_sqlite::CaseReadAccess;
use std::io::Write;

pub fn export_report_for_case(
    mut context: ReportExportContext<'_>,
) -> Result<ReportHistoryItem, ReportError> {
    let id = uuid::Uuid::new_v4().to_string();
    let record = ReportRecord {
        id: id.clone(),
        case_id: context.case.id.0.clone(),
        template_id: "structured-summary".into(),
        file_name: format!("report-{id}.{}", context.request.format.extension()),
        created_by: context.case.examiner.clone().unwrap_or_default(),
        status: "running".into(),
        progress: Some(0),
        created_at: chrono::Utc::now().to_rfc3339(),
        request_json: serde_json::to_string(context.request)
            .map_err(|error| ReportError::Other(error.to_string()))?,
        error_code: None,
        error_message: None,
        file_size: None,
        sha256: None,
    };
    ReportRepo::new(&*context.connection).insert(&record)?;
    let generated = generate(&mut context, &record);
    match generated {
        Ok(()) => {}
        Err(error) => {
            let (status, code, message) = failure_details(&error);
            tracing::error!(report_id = %id, error = %error, "Report export failed");
            ReportRepo::new(&*context.connection).fail(&id, status, code, message)?;
            return Err(error);
        }
    }
    let record = ReportRepo::new(&*context.connection)
        .find_by_id(&context.case.id.0, &id)?
        .ok_or_else(|| ReportError::NotFound("report history record is missing".into()))?;
    super::history::from_record(record)
}

fn failure_details(error: &ReportError) -> (&'static str, &'static str, &'static str) {
    use domain::error::{ErrorCategory, ServiceErrorCategory};
    match error.category() {
        ErrorCategory::Cancelled => ("cancelled", "REPORT_CANCELLED", "报告生成已取消"),
        ErrorCategory::Io => ("failed", "REPORT_IO", "报告文件读取或写入失败"),
        ErrorCategory::Validation => (
            "failed",
            "REPORT_SOURCE_UNAVAILABLE",
            "报告来源尚未准备完成",
        ),
        ErrorCategory::Unsupported => ("failed", "REPORT_UNSUPPORTED", "报告来源暂不支持所选分析"),
        ErrorCategory::Security => ("failed", "REPORT_DESTINATION_BLOCKED", "报告保存位置不可用"),
        ErrorCategory::Timeout => ("failed", "REPORT_TIMEOUT", "报告生成超过执行时间"),
        _ => ("failed", "REPORT_DATA_INVALID", "报告摘要读取或生成失败"),
    }
}

fn generate(
    context: &mut ReportExportContext<'_>,
    record: &ReportRecord,
) -> Result<(), ReportError> {
    super::ensure_active(context.cancel)?;
    if context.request.case_id != context.case.id.0 {
        return Err(ReportError::NotFound(
            "report case does not match its context".into(),
        ));
    }
    let mut lineage =
        super::lineage::ReportLineage::new(&context.case_root.join("reports"), &record.id)?;
    let document = super::document::load(&context.read(), Some((&record.id, &mut lineage)))?;
    ReportRepo::new(&*context.connection).update_status(&record.id, "running", Some(50))?;
    let destination = evidence_access::file_service::prepare_case_managed_export_destination(
        &*context.connection,
        context.case_root,
        &context.case.id,
        &context.case_root.join("reports").join(&record.file_name),
    )?;
    let output_dir = destination
        .parent()
        .ok_or_else(|| ReportError::Other("report destination has no parent".into()))?;
    let mut temporary = tempfile::Builder::new()
        .prefix(&format!(".report-{}-", record.id))
        .tempfile_in(output_dir)?;
    let mut writer = DigestWriter::new(temporary.as_file_mut());
    reports::SummaryReportExporter::export(&mut writer, &document, context.request.format)
        .map_err(ReportError::Io)?;
    super::ensure_active(context.cancel)?;
    writer.flush()?;
    let (size, hash) = writer.finish();
    temporary.as_file().sync_all()?;
    ReportRepo::new(&*context.connection).update_status(&record.id, "running", Some(90))?;
    super::ensure_active(context.cancel)?;
    let published = temporary
        .persist_noclobber(&destination)
        .map_err(|error| ReportError::Io(error.error))?;
    if let Err(error) = complete(context, record, &document, &mut lineage, size, &hash) {
        drop(published);
        std::fs::remove_file(destination)?;
        return Err(error);
    }
    Ok(())
}

fn complete(
    context: &mut ReportExportContext<'_>,
    record: &ReportRecord,
    document: &domain::report::ReportDocument,
    lineage: &mut super::lineage::ReportLineage,
    size: u64,
    hash: &str,
) -> Result<(), ReportError> {
    use persistence_sqlite::repositories::AuditAction;
    use persistence_sqlite::repositories::AuditRepo;
    use source_kernel::source_runtime::SourcePublicationFence;
    let guards = lineage
        .scopes
        .iter()
        .cloned()
        .map(Into::into)
        .collect::<Vec<_>>();
    let scopes = std::mem::take(&mut lineage.scopes);
    let case = context.case;
    let case_root = context.case_root;
    let request = context.request;
    let cancel = context.cancel;
    let mut commit = |writer: &mut persistence_sqlite::CaseWriteSession| {
        writer.with_immediate_tx(|tx| {
            let read = ReportReadContext {
                connection: tx.read(),
                case,
                case_root,
                request,
                cancel,
            };
            let roots = lineage.publish(tx, &read, &record.id, size, hash, document)?;
            ReportRepo::new(tx).complete(&record.id, size, hash)?;
            AuditRepo::new(tx).log_with_ledger_in_transaction(
                tx,
                Some(&case.id.0),
                "system",
                &AuditAction::ReportGenerate,
                Some(&record.id),
                &serde_json::json!({"sha256":hash,"fileSize":size,"lineageRoots":roots})
                    .to_string(),
            )?;
            super::ensure_active(cancel)?;
            for scope in &scopes {
                scope.validate_full()?;
            }
            Ok(())
        })
    };
    if guards.is_empty() {
        commit(context.connection)
    } else {
        SourcePublicationFence::with_case_guards(context.connection, guards, commit)
    }
}
