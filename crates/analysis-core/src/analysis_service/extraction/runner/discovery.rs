use super::super::state::{AnalysisCheckpointKey, CleanScanKeys, DiagnosticScanKeys};
use super::*;
use crate::analysis_service::candidates::{
    evidence_candidates_for_categories_with_preparation_and_probe, magic_probe_candidate,
};
use crate::analysis_service::capability::PLUGIN_CAPABILITY_KEY;
use infrastructure::constants::IMAGE_MAGIC_HEADER_BYTES;
use infrastructure::file_magic;
use persistence_source::repositories::analysis_scan_repo::CompleteAnalysisCandidateScan;
use persistence_source::store::FileEntryRecord;
use std::collections::HashMap;

type CompleteScanKeys = HashMap<AnalysisCheckpointKey, CompleteAnalysisCandidateScan>;

pub(super) fn build_magic_probe<'a, F>(
    file_reader: &'a mut F,
) -> impl FnMut(&FileEntryRecord) -> Result<Option<&'static str>, String> + 'a
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    move |entry| {
        let candidate = magic_probe_candidate(entry);
        match file_reader(&candidate, IMAGE_MAGIC_HEADER_BYTES)
            .map_err(|error| error.to_string())?
        {
            CandidateSource::Bytes(bytes) => Ok(file_magic::detect(&bytes, "")
                .filter(|magic| magic.family == "images")
                .map(|magic| magic.file_type)),
            CandidateSource::Seekable(_)
            | CandidateSource::Reader(_)
            | CandidateSource::Deferred(_) => Ok(None),
        }
    }
}
pub(super) struct CheckpointScans {
    clean: CleanScanKeys,
    diagnostic: DiagnosticScanKeys,
    complete: CompleteScanKeys,
}

impl CheckpointScans {
    pub(super) fn existing(&self) -> ExistingCheckpoints<'_> {
        ExistingCheckpoints {
            clean: &self.clean,
            diagnostic: &self.diagnostic,
            complete: &self.complete,
        }
    }
}

pub(super) fn load_checkpoint_scans(
    conn: &(impl SourceReadAccess + ?Sized),
    progress: &mut ExtractionProgressReporter<'_>,
    baseline: Option<&super::super::AnalysisBaseline>,
) -> Result<CheckpointScans, AnalysisServiceError> {
    let started = Instant::now();
    let checkpoint_permitted = baseline
        .map(|baseline| baseline.permits_checkpoints(conn))
        .transpose()?
        .unwrap_or(true);
    let scans = if checkpoint_permitted {
        CheckpointScans {
            clean: existing_clean_scan_keys(conn)?,
            diagnostic: existing_diagnostic_scan_keys(conn)?,
            complete: existing_complete_scan_keys(conn)?,
        }
    } else {
        CheckpointScans {
            clean: Default::default(),
            diagnostic: Default::default(),
            complete: Default::default(),
        }
    };
    let records = scans.clean.len() + scans.diagnostic.len() + scans.complete.len();
    progress.report_work(
        AnalysisWorkStageDto::CheckpointValidation,
        started,
        records as u64,
        0,
        true,
    );
    Ok(scans)
}

pub(super) fn guarded_candidate_reader<F>(
    mut file_reader: F,
) -> impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    move |candidate, read_limit| {
        if let Some(warning) = encrypted_candidate_warning(candidate) {
            return Err(FileServiceError::Unsupported(warning));
        }
        file_reader(candidate, read_limit)
    }
}

pub(super) fn discover_run_candidates(
    conn: &(impl SourceReadAccess + ?Sized),
    platform: DataSourcePlatform,
    selected: &[AnalysisCapability],
    plugin_extractors: &[&PluginExtractor],
    cancel_token: &AtomicBool,
    progress: &mut ExtractionProgressReporter<'_>,
    probe: &mut dyn FnMut(&FileEntryRecord) -> Result<Option<&'static str>, String>,
) -> Result<
    (
        Vec<EvidenceCandidate>,
        Option<LinuxCatalogMetadata>,
        PreparationCatalog,
    ),
    AnalysisServiceError,
> {
    let categories = discovery_categories(selected);
    let started = Instant::now();
    let (mut candidates, kernel, mut preparation_catalog) =
        evidence_candidates_for_categories_with_preparation_and_probe(
            conn,
            &categories,
            cancel_token,
            probe,
            |records| {
                progress.report_work(AnalysisWorkStageDto::Discovery, started, records, 0, false);
            },
        )?;
    let discovery_plugins = plugin_extractors
        .iter()
        .map(|plugin| *plugin as &dyn ArtifactExtractor)
        .collect::<Vec<_>>();
    candidates.append(&mut discover_plugin_candidates(
        conn,
        &discovery_plugins,
        cancel_token,
    )?);
    if preparation_catalog.scanned_records() == 0
        && candidates
            .iter()
            .any(|candidate| candidate.category == PLUGIN_CAPABILITY_KEY)
    {
        preparation_catalog =
            PreparationCatalog::load_from_source(conn, cancel_token, |records| {
                progress.report_work(AnalysisWorkStageDto::Discovery, started, records, 0, false);
            })?;
    }
    order_candidates_for_extraction(conn, platform, &mut candidates);
    let linux_catalog = (platform == DataSourcePlatform::Linux
        && selected
            .iter()
            .any(|capability| capability.read_policy == CandidateReadPolicy::LinuxPathAware))
    .then(|| LinuxCatalogMetadata::from_discovery(&candidates, kernel));
    progress.report_work(
        AnalysisWorkStageDto::Discovery,
        started,
        preparation_catalog.scanned_records(),
        0,
        true,
    );
    Ok((candidates, linux_catalog, preparation_catalog))
}

pub(super) fn begin_streamed_output(
    conn: &(impl SourceReadAccess + ?Sized),
    cancel_token: &AtomicBool,
    progress: &mut ExtractionProgressReporter<'_>,
    baseline: Option<&super::super::AnalysisBaseline>,
) -> Result<native_output::StreamingGeneration, AnalysisServiceError> {
    let output_source_id = resolve_output_data_source_id(conn)?;
    let started = Instant::now();
    let report = |copy: persistence_source::store::SourceCloneProgress| {
        progress.report_work(
            AnalysisWorkStageDto::GenerationClone,
            started,
            copy.records_copied,
            copy.bytes_copied,
            copy.durable,
        );
    };
    let output = match baseline {
        Some(baseline) => native_output::baseline::begin_streaming_from_baseline(
            conn,
            &output_source_id,
            baseline,
            cancel_token,
            report,
        ),
        None => native_output::begin_streaming(conn, &output_source_id, cancel_token, report),
    }?;
    Ok(output)
}
