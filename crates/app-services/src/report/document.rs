use analysis_core::analysis_service::report_summary::ReportSummaryAccumulator;
use domain::evidence_lineage::GenerationRef;
use persistence_source::runtime::ReadOnlySourceStorageHandle;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceStorage, source_revision_repo::SourceRevisionRepo,
};
use source_kernel::source_runtime::{
    read_scope::SourceReadScope, snapshot_analysis::acquire_published_scope,
};
use transport::dto::{ReportDocumentDto, ReportSourceDto, ReportSourceSummaryDto};

use super::{lineage::ReportLineage, ReportError, ReportExportContext};

pub(super) fn load(
    context: &ReportExportContext<'_>,
    mut lineage: Option<(&str, &mut ReportLineage)>,
) -> Result<ReportDocumentDto, ReportError> {
    let mut sources = Vec::new();
    for (source, storage) in
        source_kernel::source_db::ready_data_sources(context.connection, &context.case.id)?
    {
        if context
            .request
            .data_source_id
            .as_ref()
            .is_some_and(|id| id != &source.id.0)
        {
            continue;
        }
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
    Ok(ReportDocumentDto {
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
) -> Result<ReportSourceDto, ReportError> {
    domain::DataSourcePlatform::parse_explicit(&storage.platform)
        .map_err(|error| ReportError::Unsupported(error.to_string()))?;
    let revision = SourceRevisionRepo::new(context.connection)
        .current(&context.case.id.0, &source.id.0)?
        .0;
    let scope = acquire_published_scope(context.case_root, &revision)?;
    let generation = GenerationRef::new(revision.clone(), scope.generation_identity())?;
    let handle = source_kernel::source_db::open_registered_fjall_source_read_only(
        context.case_root,
        &source.id,
    )
    .map_err(|error| ReportError::Other(error.to_string()))?;
    if let Some((_, lineage)) = &mut lineage {
        lineage.begin_source(
            scope.clone(),
            source_kernel::source_runtime::object_version::for_revision(
                context.connection,
                &revision,
            )?,
        )?;
    }
    let summary = summarize(context, &handle, &scope, lineage)?;
    scope.validate_full()?;
    Ok(ReportSourceDto {
        data_source_id: source.id.0,
        name: source.name,
        platform: storage.platform,
        generation: generation.generation().into(),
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
    mut lineage: Option<(&str, &mut ReportLineage)>,
) -> Result<ReportSourceSummaryDto, ReportError> {
    let snapshot = handle.snapshot();
    let source = &scope.source().source_id;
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
                128,
                4 * 1024 * 1024,
            )
            .map_err(std::io::Error::other)?;
        let mut records = Vec::new();
        for record in page.records {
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
    Ok(accumulator.finish())
}
