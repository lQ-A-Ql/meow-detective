use analysis_core::analysis_service::report_summary::ReportSummaryAccumulator;
use domain::report::{ReportDocument, ReportSource, ReportSourceSummary};
use persistence_source::runtime::ReadOnlySourceStorageHandle;
use persistence_sqlite::repositories::datasource_repo::DataSourceStorage;
use source_kernel::source_runtime::{
    read_scope::SourceReadScope, snapshot_analysis::acquire_published_scope,
};

use super::{
    lineage::ReportLineage, selection::SelectedAnalysis, ReportError, ReportExportContext,
};

pub(super) fn load(
    context: &ReportExportContext<'_>,
    mut lineage: Option<(&str, &mut ReportLineage)>,
) -> Result<ReportDocument, ReportError> {
    let mut sources = Vec::new();
    let selected =
        source_kernel::source_db::ready_data_sources(context.connection, &context.case.id)?
            .into_iter()
            .filter(|(source, _)| {
                context
                    .request
                    .data_source_id
                    .as_ref()
                    .is_none_or(|id| id == &source.id.0)
            })
            .collect::<Vec<_>>();
    super::selection::validate(
        context,
        selected
            .iter()
            .map(|(source, _)| source.id.0.as_str())
            .collect(),
    )?;
    for (source, storage) in selected {
        super::ensure_active(context.cancel)?;
        sources.push(read_source(
            context,
            source,
            storage,
            lineage.as_mut().map(|(id, value)| (*id, &mut **value)),
        )?);
    }
    if context.request.data_source_id.is_some() && sources.is_empty() {
        return Err(ReportError::NotFound(
            "report data source is not ready in the active case".into(),
        ));
    }
    Ok(ReportDocument {
        case_id: context.case.id.0.clone(),
        case_name: context.case.name.clone(),
        case_number: context.case.number.clone(),
        examiner: context.case.examiner.clone(),
        generated_at: chrono::Utc::now().to_rfc3339(),
        scope: context.request.scope.clone(),
        sources,
    })
}

fn read_source(
    context: &ReportExportContext<'_>,
    source: domain::DataSource,
    storage: DataSourceStorage,
    mut lineage: Option<(&str, &mut ReportLineage)>,
) -> Result<ReportSource, ReportError> {
    domain::DataSourcePlatform::parse_explicit(&storage.platform)
        .map_err(|error| ReportError::Unsupported(error.to_string()))?;
    let analysis = super::selection::resolve(context, &source.id.0)?;
    let revision = &analysis.receipt.source_revision;
    let scope = acquire_published_scope(context.case_root, revision)?;
    let handle = persistence_source::runtime::open_source_generation_read_only(
        context.case_root,
        &source.id.0,
        &analysis.processing.manifest.generation,
    )?;
    let manifest = handle.verified_catalog_manifest(&source.id.0, context.cancel)?;
    if manifest.immutable_data_digest != analysis.processing.manifest.catalog.immutable_data_digest
        || scope.generation_identity() != analysis.receipt.generation_identity
        || scope.fingerprint() != analysis.receipt.scope_fingerprint
    {
        return Err(ReportError::AnalysisChanged);
    }
    if let Some((_, lineage)) = &mut lineage {
        lineage.begin_source(
            context.connection,
            scope.clone(),
            source_kernel::source_runtime::object_version::for_revision(
                context.connection,
                revision,
            )?,
            &analysis,
        )?;
    }
    let summary = summarize(context, &handle, &scope, &analysis, lineage)?;
    scope.validate_full()?;
    Ok(ReportSource {
        data_source_id: source.id.0,
        name: source.name,
        platform: storage.platform,
        generation: analysis.processing.manifest.generation.clone(),
        analysis_receipt: domain::evidence_lineage::ReceiptRef::from_snapshot(&analysis.receipt)?,
        result_sha256: analysis.reference.output_sha256,
        result_manifest_sha256: analysis.reference.manifest_sha256,
        hash_status: serde_json::to_value(&source.provenance.hash_status)
            .map_err(|error| ReportError::Other(error.to_string()))?
            .as_str()
            .ok_or_else(|| ReportError::Other("source hash status is invalid".into()))?
            .to_owned(),
        summary_available: true,
        summary,
    })
}

fn summarize(
    context: &ReportExportContext<'_>,
    handle: &ReadOnlySourceStorageHandle,
    scope: &SourceReadScope,
    analysis: &SelectedAnalysis,
    mut lineage: Option<(&str, &mut ReportLineage)>,
) -> Result<ReportSourceSummary, ReportError> {
    let snapshot = handle.snapshot();
    let source = &scope.source().source_id;
    if handle.artifact_cursor_revision(&snapshot)? != analysis.processing.manifest.artifact_revision
    {
        return Err(ReportError::AnalysisChanged);
    }
    let mut verification =
        persistence_sqlite::repositories::evidence_lineage_repo::AnalysisRecordSetVerifier::artifacts(
            &analysis.receipt,
            &serde_json::to_value(&analysis.processing)?,
        )?;
    let catalog = handle
        .catalog_handle(source)
        .map_err(std::io::Error::other)?;
    let catalog_snapshot = catalog.snapshot();
    handle
        .require_projection_complete(&snapshot, source)
        .map_err(std::io::Error::other)?;
    let _memory = source_kernel::resource_budget::current_pool()
        .acquire(
            source_kernel::resource_budget::Resources {
                bytes: 12 * 1024 * 1024,
                ..Default::default()
            },
            Some(context.cancel),
        )
        .map_err(source_kernel::resource_budget::ResourceError::into_io)?;
    let mut accumulator = ReportSummaryAccumulator::default();
    let mut cursor = None;
    let selected = &context.request.scope;
    let sections = [
        selected.operating_system,
        selected.hardware,
        selected.browsers,
        selected.email,
    ];
    loop {
        super::ensure_active(context.cancel)?;
        let page = handle
            .artifact_list_by_source_bounded(
                &snapshot,
                source,
                cursor.as_deref(),
                domain::report::REPORT_INPUT_PAGE_ROWS as u32,
                4 * 1024 * 1024,
            )
            .map_err(std::io::Error::other)?;
        let mut records = Vec::new();
        for record in page.records {
            verification.record_artifact(&serde_json::to_value(&record)?)?;
            if accumulator
                .push_selected(&record.artifact_type, &record.attrs, &sections)
                .map_err(std::io::Error::other)?
            {
                if let Some(file) = &record.source_object_id {
                    if catalog
                        .catalog_get(&catalog_snapshot, source, file)
                        .map_err(std::io::Error::other)?
                        .is_none()
                    {
                        return Err(persistence_sqlite::repositories::evidence_lineage_repo::LineageRepoError::Binding(
                            "report artifact source file",
                        ).into());
                    }
                }
                records.push(record);
            }
        }
        if let Some((id, lineage)) = &mut lineage {
            lineage.page(id, &records)?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    verification.finish()?;
    Ok(accumulator.finish())
}
