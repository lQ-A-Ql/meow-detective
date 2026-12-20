use super::{
    admission::{self, ProcessingInput},
    android, artifacts, graph, platform, record_sets,
    result::WorkOutput,
    search, timeline, NativeProcessingError, NativeProcessingKind, NativeProcessingManifest,
    NativeProcessingRequest, NativeProcessingResult,
};

pub fn execute_native_processing(
    mut request: NativeProcessingRequest<'_>,
) -> Result<NativeProcessingResult, NativeProcessingError> {
    let _budget = request.run_budget.enter();
    let mut input = admission::open(&request)?;
    let artifact_processing = matches!(
        request.kind,
        NativeProcessingKind::Artifacts
            | NativeProcessingKind::Email
            | NativeProcessingKind::Plugins
    );
    let baseline = artifact_processing
        .then(|| {
            analysis_core::analysis_service::AnalysisBaseline::resolve(
                &*request.case_conn,
                request.case_root,
                &request.scope,
                &request.cancel,
            )
        })
        .transpose()?;
    let plugin_policy = matches!(
        request.kind,
        NativeProcessingKind::Artifacts | NativeProcessingKind::Plugins
    )
    .then(|| request.read_runtime.plugin_policy_identity(input.platform));
    let native =
        persistence_source::runtime::open_source_read_only(request.case_root, &input.source_id.0)?;
    let before = native.verified_catalog_manifest(&input.source_id.0, &request.cancel)?;
    drop(native);
    let stage = match request.kind {
        NativeProcessingKind::Graph => Some("fileGraph"),
        NativeProcessingKind::Search => Some("search"),
        NativeProcessingKind::Timeline => Some("timeline"),
        _ => None,
    };
    let mut run = || execute_kind(&mut request, &mut input, baseline.as_ref());
    let output = match stage {
        Some(stage) => crate::postprocess_timing::measure(stage, run),
        None => run(),
    };
    admission::check_cancel(&request.cancel)?;
    let output = output?;
    if plugin_policy.as_ref().is_some_and(|expected| {
        output
            .details
            .get("pluginPolicy")
            .and_then(serde_json::Value::as_str)
            != Some(expected.as_str())
    }) {
        return Err(NativeProcessingError::GenerationChanged);
    }
    input.publication.validate()?;
    finish_result(&request, input, baseline, output, before, plugin_policy)
}

fn finish_result(
    request: &NativeProcessingRequest<'_>,
    input: ProcessingInput,
    baseline: Option<analysis_core::analysis_service::AnalysisBaseline>,
    mut output: WorkOutput,
    before: persistence_source::store::SourceGenerationManifest,
    plugin_policy: Option<String>,
) -> Result<NativeProcessingResult, NativeProcessingError> {
    let generation = persistence_source::control::generation_name(&input.source)?;
    if output.generation.as_ref().is_some_and(|owner| {
        owner.path().file_name().and_then(|name| name.to_str()) != Some(generation.as_str())
    }) {
        return Err(NativeProcessingError::GenerationChanged);
    }
    let native_handle = persistence_source::runtime::open_source_generation_read_only(
        request.case_root,
        &input.source_id.0,
        &generation,
    )?;
    let catalog = native_handle.generation_manifest(&input.source_id.0)?;
    if catalog.immutable_data_digest != before.immutable_data_digest {
        return Err(NativeProcessingError::GenerationChanged);
    }
    let snapshot = native_handle.snapshot();
    output.counts.catalog_records = native_handle.catalog_count(&snapshot, &input.source_id.0)?;
    output.counts.artifact_records = native_handle.artifact_count(&snapshot, &input.source_id.0)?;
    output.counts.timeline_records =
        native_handle.timeline_count_by_time(&snapshot, &input.source_id.0, None, None)?;
    let artifact_revision = native_handle.artifact_cursor_revision(&snapshot)?;
    let timeline_revision = native_handle.timeline_cursor_revision(&snapshot)?;
    let record_sets = record_sets::collect(request, &input, &native_handle, &snapshot)?;
    let selected_categories = selected_categories(request.kind, input.platform)?;
    let mut covered_categories = baseline
        .as_ref()
        .map(|baseline| baseline.covered_categories().clone())
        .unwrap_or_default();
    covered_categories.retain(|category| !selected_categories.contains(category));
    if output.counts.failed_inputs == 0 && output.counts.retryable_failures == 0 {
        covered_categories.extend(selected_categories.iter().cloned());
    }
    if request.kind == NativeProcessingKind::Android {
        output.counts.parser_records = record_sets[0].record_count;
    }
    if let Some(baseline) = &baseline {
        baseline.require_reused_generation(&generation)?;
    }
    let bound_root =
        persistence_source::runtime::source_storage_root(request.case_root, &input.source_id.0)?;
    if bound_root.canonicalize()? != native_handle.source_root().canonicalize()? {
        return Err(NativeProcessingError::GenerationChanged);
    }
    let summary = serde_json::to_vec(&(
        &input.revision,
        request.kind,
        input.platform.as_storage_str(),
        &generation,
        &catalog,
        artifact_revision,
        timeline_revision,
        &record_sets,
        &selected_categories,
        &covered_categories,
        baseline.as_ref().and_then(|baseline| baseline.reference()),
        &plugin_policy,
        &output.counts,
        &output.details,
        &output.diagnostics,
    ))?;
    input.publication.validate()?;
    admission::check_cancel(&request.cancel)?;
    Ok(NativeProcessingResult {
        source_revision: input.revision,
        kind: request.kind,
        platform: input.platform,
        counts: output.counts,
        diagnostics: output.diagnostics,
        manifest: NativeProcessingManifest {
            generation,
            catalog,
            artifact_revision,
            timeline_revision,
            record_sets,
            selected_categories,
            covered_categories,
            baseline: baseline
                .as_ref()
                .and_then(|baseline| baseline.reference().cloned()),
            plugin_policy,
            summary_sha256: infrastructure::hashing::sha256_bytes(&summary),
        },
        details: output.details,
    })
}

fn selected_categories(
    kind: NativeProcessingKind,
    platform: domain::DataSourcePlatform,
) -> Result<std::collections::BTreeSet<String>, NativeProcessingError> {
    let categories: &[&str] = match kind {
        NativeProcessingKind::Plugins => &["PluginArtifacts"],
        NativeProcessingKind::Email => &["Email"],
        NativeProcessingKind::Artifacts => {
            super::artifact_categories::artifact_extraction_categories(platform)
                .ok_or(NativeProcessingError::UnsupportedInput { kind })?
        }
        _ => &[],
    };
    Ok(categories
        .iter()
        .map(|category| (*category).to_owned())
        .collect())
}

fn execute_kind(
    request: &mut NativeProcessingRequest<'_>,
    input: &mut ProcessingInput,
    baseline: Option<&analysis_core::analysis_service::AnalysisBaseline>,
) -> Result<WorkOutput, NativeProcessingError> {
    match request.kind {
        NativeProcessingKind::Graph => input
            .publication
            .with_source_fence(&mut input.source, |source| {
                graph::project(source, &input.source_id, &request.cancel)
            }),
        NativeProcessingKind::Platform => Ok(platform::inspect(input.platform)),
        NativeProcessingKind::Artifacts
        | NativeProcessingKind::Email
        | NativeProcessingKind::Plugins => artifacts::execute(
            request,
            input,
            baseline.ok_or(NativeProcessingError::InvalidRequest("analysis baseline"))?,
        ),
        NativeProcessingKind::Search => search::execute(request, input),
        NativeProcessingKind::Timeline => {
            let case_id = &input.case_id.0;
            let source_id = &input.source_id.0;
            let progress = |work, done, total| {
                if let Some(progress) = request.progress {
                    progress.timeline(case_id, source_id, work, done, total);
                }
            };
            input
                .publication
                .with_source_fence(&mut input.source, |source| {
                    timeline::project(
                        source,
                        input.platform,
                        &request.cancel,
                        request.projection_policy,
                        request.progress.map(|_| {
                            &progress as &crate::timeline_projection::TimelineProgressCallback<'_>
                        }),
                    )
                })
        }
        NativeProcessingKind::Android => android::execute(request, input),
    }
}
