use super::extraction;
use crate::analysis_service::{
    extraction::{AnalysisExtractionExecution, ExtractionProgressUpdate},
    AnalysisInput, AnalysisServiceError,
};
use domain::analysis_query::{
    AnalysisExtractionPhaseDto, AnalysisWorkProgressDto, AnalysisWorkStageDto,
};

use std::time::{Duration, Instant};

pub(super) struct CompletionContext<'a, 'case> {
    pub input: &'a mut AnalysisInput<'case>,
    pub admission_ms: u64,
    pub source_read_count: u64,
    pub source_read_elapsed: Duration,
}

pub(super) fn finish(
    context: CompletionContext<'_, '_>,
    extraction: &mut Result<AnalysisExtractionExecution, AnalysisServiceError>,
    readers: &super::parallel_reads::ParallelArtifactReads,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    terminal: Vec<ExtractionProgressUpdate>,
) -> Result<(), AnalysisServiceError> {
    if extraction.is_err() {
        for update in terminal
            .into_iter()
            .filter(|update| update.phase == AnalysisExtractionPhaseDto::Failed)
        {
            progress(update);
        }
        return Ok(());
    }
    let post_started = Instant::now();
    if let Ok(execution) = extraction {
        let audit = Instant::now();
        record_audit(context.input, execution);
        let records = execution.plugin_loads.len()
            + execution.plugin_rejections.len()
            + execution.plugin_extract_failures.len();
        record_work(
            execution,
            progress,
            terminal.first(),
            AnalysisWorkStageDto::Audit,
            audit,
            records as u64,
        );
    }
    let locators = Instant::now();
    let source_id = context.input.source_id().clone();
    extraction::finish_extraction(extraction, &source_id, context.input, readers)?;
    if let Ok(execution) = extraction {
        record_work(
            execution,
            progress,
            terminal.first(),
            AnalysisWorkStageDto::LocatorFlush,
            locators,
            0,
        );
        let completion = Instant::now();
        super::generation_gc::request(context.input.case_root(), context.input.source_id())?;
        extraction::record_extraction_metrics(
            execution,
            context.admission_ms,
            context.source_read_count,
            context.source_read_elapsed,
        );
        record_work(
            execution,
            progress,
            terminal.first(),
            AnalysisWorkStageDto::Completion,
            completion,
            0,
        );
    }
    for update in terminal {
        progress(update);
    }
    if let Ok(execution) = extraction {
        execution.persistence_elapsed_ms = execution
            .persistence_elapsed_ms
            .saturating_add(u64::try_from(post_started.elapsed().as_millis()).unwrap_or(u64::MAX));
    }
    Ok(())
}

fn record_audit(input: &mut AnalysisInput<'_>, execution: &AnalysisExtractionExecution) {
    let case_id = input.case_id().clone();
    let source_id = input.source_id().clone();
    let result = input.with_case_fence(|case| {
        case.with_immediate_tx(|transaction| {
            extraction::record_plugin_audit_trail(
                transaction,
                &case_id,
                &source_id,
                &execution.plugin_loads,
                &execution.plugin_rejections,
                &execution.plugin_extract_failures,
            );
            Ok(())
        })
    });
    if let Err(error) = result {
        tracing::warn!("plugin audit event could not be recorded: {error}");
    }
}

fn record_work(
    execution: &mut AnalysisExtractionExecution,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    terminal: Option<&ExtractionProgressUpdate>,
    stage: AnalysisWorkStageDto,
    started: Instant,
    records: u64,
) {
    let work = AnalysisWorkProgressDto {
        stage,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        records,
        bytes: 0,
        complete: true,
    };
    execution.work_metrics.push(work.clone());
    if let Some(template) = terminal {
        let mut update = template.clone();
        update.phase = AnalysisExtractionPhaseDto::Persisting;
        update.detail = crate::analysis_service::extraction::PERSISTING_DETAIL.to_owned();
        update.work = Some(work);
        progress(update);
    }
}
