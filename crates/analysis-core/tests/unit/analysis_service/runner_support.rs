use crate::analysis_service::{
    extraction::{
        run_analysis_extraction_with_source_and_progress, CandidateReadResult, CandidateSource,
        ExtractionProgressUpdate,
    },
    AnalysisExtractionExecution, AnalysisServiceError, EvidenceCandidate,
};
use analysis_plugins::plugin_loader::PluginLoadReport;
use domain::{analysis_query::AnalysisExtractionRunDto, DataSourcePlatform, FileEntryId};
use evidence_access::file_service::FileServiceError;
use rusqlite::Connection;
use std::io::Read;
use std::sync::atomic::AtomicBool;

pub(crate) fn run_analysis_extraction<E: Into<FileServiceError>>(
    connection: &Connection,
    case_id: &str,
    platform: DataSourcePlatform,
    categories: &[&str],
    mut file_reader: impl FnMut(&FileEntryId) -> Result<Box<dyn Read>, E>,
) -> Result<AnalysisExtractionRunDto, AnalysisServiceError> {
    run_analysis_extraction_with_reader_limits(
        connection,
        case_id,
        platform,
        categories,
        |file_id, _limit| file_reader(file_id),
    )
}

pub(crate) fn run_analysis_extraction_with_reader_limits<E: Into<FileServiceError>>(
    connection: &Connection,
    case_id: &str,
    platform: DataSourcePlatform,
    categories: &[&str],
    file_reader: impl FnMut(&FileEntryId, usize) -> Result<Box<dyn Read>, E>,
) -> Result<AnalysisExtractionRunDto, AnalysisServiceError> {
    run_analysis_extraction_with_cancel(
        connection,
        case_id,
        platform,
        categories,
        &AtomicBool::new(false),
        file_reader,
    )
}

pub(crate) fn run_analysis_extraction_with_cancel<E: Into<FileServiceError>>(
    connection: &Connection,
    case_id: &str,
    platform: DataSourcePlatform,
    categories: &[&str],
    cancel: &AtomicBool,
    mut file_reader: impl FnMut(&FileEntryId, usize) -> Result<Box<dyn Read>, E>,
) -> Result<AnalysisExtractionRunDto, AnalysisServiceError> {
    run_analysis_extraction_with_source(
        connection,
        case_id,
        platform,
        categories,
        cancel,
        &mut |_| {},
        |candidate, limit| {
            file_reader(&candidate.file_id, limit)
                .map(CandidateSource::Reader)
                .map_err(Into::into)
        },
    )
    .map(|execution| execution.dto)
}

pub(crate) fn run_analysis_extraction_with_source(
    connection: &Connection,
    case_id: &str,
    platform: DataSourcePlatform,
    categories: &[&str],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    file_reader: impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    run_analysis_extraction_with_plugin_loader(
        ExtractionTestInput {
            connection,
            case_id,
            platform,
            categories,
        },
        cancel,
        progress,
        file_reader,
        &analysis_plugins::plugin_loader::load_all_report,
    )
}

pub(crate) struct ExtractionTestInput<'input> {
    pub connection: &'input Connection,
    pub case_id: &'input str,
    pub platform: DataSourcePlatform,
    pub categories: &'input [&'input str],
}

pub(crate) fn run_analysis_extraction_with_plugin_loader(
    input: ExtractionTestInput<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    file_reader: impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    plugin_loader: &dyn Fn() -> PluginLoadReport,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    if input.connection.path().is_some_and(|path| !path.is_empty()) {
        super::reseal_source_generation(input.connection);
    }
    run_analysis_extraction_with_source_and_progress(
        input.connection,
        input.case_id,
        input.platform,
        input.categories,
        None,
        cancel,
        None,
        None,
        plugin_loader,
        progress,
        file_reader,
    )
}
