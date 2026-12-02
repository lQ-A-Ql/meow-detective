use super::{
    admission::{self, ProcessingInput},
    android, artifacts, graph, platform, record_sets,
    result::WorkOutput,
    search, timeline, NativeProcessingError, NativeProcessingKind, NativeProcessingManifest,
    NativeProcessingRequest, NativeProcessingResult,
};

pub fn execute_native_processing(
    request: NativeProcessingRequest<'_>,
) -> Result<NativeProcessingResult, NativeProcessingError> {
    let _budget = request.run_budget.enter();
    let input = admission::open(&request)?;
    let native = persistence_source::runtime::open_source_read_only(
        request.case_root,
        &request.source_id.0,
    )?;
    let before = native.verified_catalog_manifest(&request.source_id.0, &request.cancel)?;
    drop(native);
    let output = execute_kind(&request, &input);
    admission::check_cancel(&request.cancel)?;
    let mut output = output?;
    input.publication.validate()?;
    let native = persistence_source::runtime::open_source_read_only(
        request.case_root,
        &request.source_id.0,
    )?;
    let catalog = native.verified_catalog_manifest(&request.source_id.0, &request.cancel)?;
    if catalog.immutable_data_digest != before.immutable_data_digest {
        return Err(NativeProcessingError::GenerationChanged);
    }
    let snapshot = native.snapshot();
    output.counts.catalog_records = native.catalog_count(&snapshot, &request.source_id.0)?;
    output.counts.artifact_records = native.artifact_count(&snapshot, &request.source_id.0)?;
    output.counts.timeline_records =
        native.timeline_count_by_time(&snapshot, &request.source_id.0, None, None)?;
    let artifact_revision = native.artifact_cursor_revision(&snapshot)?;
    let timeline_revision = native.timeline_cursor_revision(&snapshot)?;
    let record_sets = record_sets::collect(&request, &native, &snapshot)?;
    if request.kind == NativeProcessingKind::Android {
        output.counts.parser_records = record_sets[0].record_count;
    }
    let generation = persistence_source::detail::generation_name(&input.source)?;
    let bound_root =
        persistence_source::runtime::source_storage_root(request.case_root, &request.source_id.0)?;
    if bound_root.canonicalize()? != native.source_root().canonicalize()? {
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
            summary_sha256: infrastructure::hashing::sha256_bytes(&summary),
        },
        details: output.details,
    })
}

fn execute_kind(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
) -> Result<WorkOutput, NativeProcessingError> {
    match request.kind {
        NativeProcessingKind::Graph => {
            let _fence = input.publication.fence_connection(&input.source);
            graph::project(&input.source, request.source_id, &request.cancel)
        }
        NativeProcessingKind::Platform => Ok(platform::inspect(input.platform)),
        NativeProcessingKind::Artifacts | NativeProcessingKind::Email => {
            artifacts::execute(request, input)
        }
        NativeProcessingKind::Search => search::execute(request, input),
        NativeProcessingKind::Timeline => {
            let _fence = input.publication.fence_connection(&input.source);
            let progress = |work, done, total| {
                if let Some(progress) = request.progress {
                    progress.timeline(&request.case_id.0, &request.source_id.0, work, done, total);
                }
            };
            timeline::project(
                &input.source,
                input.platform,
                &request.cancel,
                request.projection_policy,
                request.progress.map(|_| {
                    &progress as &crate::timeline_projection::TimelineProgressCallback<'_>
                }),
            )
        }
        NativeProcessingKind::Android => android::execute(request, input),
    }
}
