use super::result::{ready_corrupt_input, ready_warning};
use super::*;
use crate::analysis_service::capability::CandidateReadPolicy;
use crate::analysis_service::extraction::linux::linux_candidate_read_limit;
use crate::analysis_service::extraction::reader::read_candidate_source_with_progress;
use evidence_access::file_service::{
    analyze_image, ImageAnalyzeOptions, ImageByteSource, ImageStructureError, SeekableSource,
    ANALYSIS_SCAN_LIMIT, BUFFER_FALLBACK_LIMIT,
};
use std::io::Cursor;

const MAX_PLUGIN_INPUT_BYTES: usize = 128 * 1024 * 1024;

pub(super) fn estimated_input_weight(item: &CandidateWorkItem) -> usize {
    if item.capability.read_policy == CandidateReadPolicy::RegistryPreload
        || item.candidate.encrypted
        || is_unsupported_linux_candidate(&item.candidate)
    {
        return 0;
    }
    if item.capability.read_policy == CandidateReadPolicy::ImageStructure {
        return usize::try_from(item.candidate.size.min(ANALYSIS_SCAN_LIMIT as u64))
            .unwrap_or(ANALYSIS_SCAN_LIMIT);
    }
    let read_limit = candidate_read_limit(&item.candidate, item.capability);
    let primary = usize::try_from(item.candidate.size.min(read_limit as u64)).unwrap_or(read_limit);
    item.candidate
        .companions
        .iter()
        .fold(primary, |weight, companion| {
            weight.saturating_add(usize::try_from(companion.size).unwrap_or(usize::MAX))
        })
}

pub(super) fn candidate_read_limit(
    candidate: &EvidenceCandidate,
    capability: AnalysisCapability,
) -> usize {
    if capability.key == "BrowserHistory" && super::super::browser::is_sqlite_path(&candidate.path)
    {
        return artifacts_browser::sqlite::MAX_DATABASE_BYTES;
    }
    if capability.read_policy == CandidateReadPolicy::LinuxPathAware
        && crate::analysis_service::extraction::containerd_images::is_metadata_path(
            &normalize_evidence_path(&candidate.path),
        )
    {
        return 32 * 1024 * 1024;
    }
    match capability.read_policy {
        CandidateReadPolicy::Bounded(limit) => limit,
        CandidateReadPolicy::Full => MAX_PLUGIN_INPUT_BYTES.saturating_add(1),
        CandidateReadPolicy::LinuxPathAware => {
            linux_candidate_read_limit(&normalize_evidence_path(&candidate.path))
        }
        CandidateReadPolicy::RegistryPreload => 0,
        CandidateReadPolicy::ImageStructure => BUFFER_FALLBACK_LIMIT,
    }
}

pub(super) fn prepare_source<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
) -> Result<PreparedWork<PreparedCandidate, CandidateCompletion>, AnalysisServiceError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let read_limit = candidate_read_limit(&candidate, capability);
    if capability.read_policy == CandidateReadPolicy::Full
        && plugin_input_exceeds_budget(&candidate)
    {
        return Ok(ready_capability_limit(
            candidate,
            capability,
            format!("plugin input and companions exceed the {MAX_PLUGIN_INPUT_BYTES} byte budget"),
        ));
    }
    if capability.read_policy == CandidateReadPolicy::ImageStructure {
        return prepare_image_structure(coordinator, candidate, capability);
    }
    if candidate.category == "EventLogs" {
        return prepare_evtx_source(coordinator, candidate, capability, read_limit);
    }
    if super::super::uses_streaming_text_log(&candidate) {
        return super::linux_text_log::prepare(coordinator, candidate, capability);
    }

    let bytes = match read_candidate_input(coordinator, &candidate, capability, read_limit) {
        Ok(PreparedCandidateInput::Bytes(bytes)) => bytes,
        Ok(PreparedCandidateInput::Stream(open)) => {
            let weight = candidate.size.min(read_limit as u64) as usize;
            return Ok(super::streaming::prepare(
                candidate, capability, open, weight,
            ));
        }
        Ok(_) => unreachable!("candidate input contains bytes or an unopened source"),
        Err(error) => return super::result::ready_read_error(candidate, capability, error),
    };
    if capability.read_policy == CandidateReadPolicy::Full && bytes.len() as u64 != candidate.size {
        let warning = format!(
            "plugin input length mismatch: catalog={} bytes, read={} bytes",
            candidate.size,
            bytes.len()
        );
        return Ok(ready_warning(candidate, capability, warning));
    }
    if capability.read_policy == CandidateReadPolicy::LinuxPathAware
        && crate::analysis_service::extraction::containerd_images::is_metadata_path(
            &normalize_evidence_path(&candidate.path),
        )
    {
        let outcome = crate::analysis_service::extraction::containerd_images::extract(
            coordinator.context.conn,
            &candidate,
            &bytes,
            coordinator.context.cancel_token,
        )?;
        return Ok(PreparedWork::Parallel {
            input: PreparedCandidate {
                candidate,
                capability,
                input: PreparedCandidateInput::Extraction(outcome),
            },
            weight_bytes: 0,
        });
    }
    if capability.key == "BrowserHistory" && super::super::browser::is_sqlite_path(&candidate.path)
    {
        return super::browser_preparation::prepare(coordinator, candidate, capability, bytes);
    }
    let input = if capability.key == PLUGIN_CAPABILITY_KEY {
        let companions = match read_plugin_companions(coordinator, &candidate, capability) {
            Ok(companions) => companions,
            Err(error) => return super::result::ready_read_error(candidate, capability, error),
        };
        PreparedCandidateInput::Plugin {
            primary: bytes,
            companions,
        }
    } else {
        PreparedCandidateInput::Bytes(bytes)
    };
    let weight_bytes = prepared_input_bytes(&input);
    Ok(PreparedWork::Parallel {
        input: PreparedCandidate {
            candidate,
            capability,
            input,
        },
        weight_bytes,
    })
}

fn prepared_input_bytes(input: &PreparedCandidateInput) -> usize {
    match input {
        PreparedCandidateInput::Plugin {
            primary,
            companions,
        } => companions.iter().fold(primary.len(), |total, companion| {
            total.saturating_add(companion.data.len())
        }),
        PreparedCandidateInput::Bytes(bytes) => bytes.len(),
        PreparedCandidateInput::Registry | PreparedCandidateInput::Extraction(_) => 0,
        PreparedCandidateInput::Stream(_) => 2 * 1024 * 1024,
        PreparedCandidateInput::Browser { .. } => {
            unreachable!("browser candidates use the dedicated preparation path")
        }
    }
}

fn plugin_input_exceeds_budget(candidate: &EvidenceCandidate) -> bool {
    candidate
        .companions
        .iter()
        .try_fold(candidate.size, |total, companion| {
            total.checked_add(companion.size)
        })
        .is_none_or(|size| size > MAX_PLUGIN_INPUT_BYTES as u64)
}

fn read_plugin_companions<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    primary: &EvidenceCandidate,
    capability: AnalysisCapability,
) -> Result<Vec<ArtifactCompanion>, CandidateExtractionError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let mut loaded = Vec::with_capacity(primary.companions.len());
    for companion in &primary.companions {
        let candidate = EvidenceCandidate {
            file_id: companion.file_id.clone(),
            data_source_id: primary.data_source_id.clone(),
            partition_index: primary.partition_index,
            path: companion.path.clone(),
            size: companion.size,
            encrypted: companion.encrypted,
            content_identity: companion.content_identity.clone(),
            companions: Vec::new(),
            evidence_kind: "plugin-companion".to_string(),
            parser: primary.parser.clone(),
            category: primary.category.clone(),
            modified_at: primary.modified_at,
        };
        let limit = usize::try_from(companion.size)
            .unwrap_or(usize::MAX)
            .saturating_add(1);
        let data = read_candidate_bytes_with_progress(
            &candidate,
            limit,
            coordinator.context.cancel_token,
            coordinator.file_reader,
            |_| {},
        )?;
        if data.len() as u64 != companion.size {
            return Err(CandidateExtractionError::Warning(format!(
                "plugin companion length mismatch for {}: catalog={} bytes, read={} bytes",
                companion.path,
                companion.size,
                data.len()
            )));
        }
        coordinator
            .progress
            .report_read_progress(capability, primary, data.len(), limit);
        loaded.push(ArtifactCompanion {
            file_id: companion.file_id.clone(),
            file_path: companion.path.clone(),
            data,
        });
    }
    Ok(loaded)
}

fn prepare_image_structure<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
) -> Result<PreparedWork<PreparedCandidate, CandidateCompletion>, AnalysisServiceError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let source = match (coordinator.file_reader)(&candidate, 0) {
        Ok(source) => source,
        Err(_) => return Ok(image_read_failure(candidate, capability)),
    };
    let mut source: Box<dyn ImageByteSource> = match source {
        CandidateSource::Seekable(reader) => match SeekableSource::new(reader) {
            Ok(source) => Box::new(source),
            Err(_) => return Ok(image_read_failure(candidate, capability)),
        },
        CandidateSource::Bytes(bytes) => match SeekableSource::new(Cursor::new(bytes)) {
            Ok(source) => Box::new(source),
            Err(_) => return Ok(image_read_failure(candidate, capability)),
        },
        CandidateSource::Reader(reader) => {
            if candidate.size > BUFFER_FALLBACK_LIMIT as u64 {
                let warning = format!(
                    "{} image structure exceeds the buffered fallback limit",
                    candidate.path
                );
                return Ok(ready_capability_limit(candidate, capability, warning));
            }
            let bytes = match read_candidate_source_with_progress(
                &candidate,
                CandidateSource::Reader(reader),
                BUFFER_FALLBACK_LIMIT,
                coordinator.context.cancel_token,
                |bytes_read| {
                    coordinator.progress.report_read_progress(
                        capability,
                        &candidate,
                        bytes_read,
                        BUFFER_FALLBACK_LIMIT,
                    );
                },
            ) {
                Ok(bytes) => bytes,
                Err(CandidateExtractionError::Warning(_)) => {
                    return Ok(image_read_failure(candidate, capability));
                }
                Err(CandidateExtractionError::CorruptInput(reason)) => {
                    return Ok(ready_corrupt_input(candidate, capability, reason))
                }
                Err(CandidateExtractionError::Cancelled) => {
                    return Err(AnalysisServiceError::Cancelled);
                }
            };
            match SeekableSource::new(Cursor::new(bytes)) {
                Ok(source) => Box::new(source),
                Err(_) => return Ok(image_read_failure(candidate, capability)),
            }
        }
        CandidateSource::Deferred(_) => unreachable!("image structure reads are prepared locally"),
    };
    let report = match analyze_image(
        &mut *source,
        &ImageAnalyzeOptions::analysis(),
        coordinator.context.cancel_token,
    ) {
        Ok(report) => report,
        Err(ImageStructureError::Cancelled) => return Err(AnalysisServiceError::Cancelled),
        Err(ImageStructureError::Read(_)) => {
            return Ok(image_read_failure(candidate, capability));
        }
    };
    let bytes_read = usize::try_from(report.bytes_read)
        .unwrap_or(usize::MAX)
        .min(ANALYSIS_SCAN_LIMIT);
    coordinator.progress.report_read_progress(
        capability,
        &candidate,
        bytes_read,
        ANALYSIS_SCAN_LIMIT,
    );
    let outcome = super::image_metadata::extract(&candidate, &report);
    Ok(PreparedWork::Parallel {
        input: PreparedCandidate {
            candidate,
            capability,
            input: PreparedCandidateInput::Extraction(outcome),
        },
        weight_bytes: 0,
    })
}

fn image_read_failure(
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
) -> PreparedWork<PreparedCandidate, CandidateCompletion> {
    let warning = format!("{} structure read failed", candidate.path);
    ready_deferred(candidate, capability, warning)
}

fn prepare_evtx_source<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    read_limit: usize,
) -> Result<PreparedWork<PreparedCandidate, CandidateCompletion>, AnalysisServiceError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let source = match (coordinator.file_reader)(&candidate, read_limit) {
        Ok(source) => source,
        Err(error) => {
            let warning = format!("{} read failed: {error}", candidate.path);
            return Ok(ready_deferred(candidate, capability, warning));
        }
    };
    let source = match source {
        CandidateSource::Deferred(open) => {
            return Ok(super::streaming::prepare(
                candidate,
                capability,
                open,
                2 * 1024 * 1024,
            ))
        }
        CandidateSource::Seekable(reader) => {
            let result = super::super::evtx::persist_reader(
                coordinator.context.output,
                &candidate,
                reader,
                coordinator.context.cancel_token,
            );
            let kind = match result {
                Ok(observation) => CandidateCompletionKind::Persisted {
                    observation,
                    plugin_failures: Vec::new(),
                },
                Err(AnalysisServiceError::Cancelled) => {
                    return Err(AnalysisServiceError::Cancelled)
                }
                Err(AnalysisServiceError::CorruptInput(error)) => {
                    CandidateCompletionKind::corrupt_input(error)
                }
                Err(error @ (AnalysisServiceError::Io(_) | AnalysisServiceError::Read(_))) => {
                    CandidateCompletionKind::Deferred(error.to_string())
                }
                Err(error) => CandidateCompletionKind::Failed(error),
            };
            return Ok(PreparedWork::Ready(CandidateCompletion {
                candidate,
                capability,
                kind,
            }));
        }
        source => source,
    };
    let probe_limit = read_limit.saturating_add(1);
    let bytes = match read_candidate_source_with_progress(
        &candidate,
        source,
        probe_limit,
        coordinator.context.cancel_token,
        |bytes_read| {
            coordinator.progress.report_read_progress(
                capability,
                &candidate,
                bytes_read.min(read_limit),
                read_limit,
            );
        },
    ) {
        Ok(bytes) => bytes,
        Err(CandidateExtractionError::Warning(warning)) => {
            return Ok(ready_deferred(candidate, capability, warning));
        }
        Err(CandidateExtractionError::CorruptInput(reason)) => {
            return Ok(ready_corrupt_input(candidate, capability, reason))
        }
        Err(CandidateExtractionError::Cancelled) => {
            return Err(AnalysisServiceError::Cancelled);
        }
    };
    if bytes.len() > read_limit || candidate.size > read_limit as u64 {
        let warning = format!(
            "{} exceeds the {} byte buffered EVTX limit and the evidence reader is not seekable",
            candidate.path, read_limit
        );
        return Ok(ready_capability_limit(candidate, capability, warning));
    }
    let weight_bytes = bytes.len();
    Ok(PreparedWork::Parallel {
        input: PreparedCandidate {
            candidate,
            capability,
            input: PreparedCandidateInput::Bytes(bytes),
        },
        weight_bytes,
    })
}

fn read_candidate_input<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    candidate: &EvidenceCandidate,
    capability: AnalysisCapability,
    read_limit: usize,
) -> Result<PreparedCandidateInput, CandidateExtractionError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let source = (coordinator.file_reader)(candidate, read_limit).map_err(|error| {
        if super::super::reader::corrupt_read(&error) {
            CandidateExtractionError::CorruptInput(error.to_string())
        } else {
            CandidateExtractionError::Warning(error.to_string())
        }
    })?;
    if let CandidateSource::Deferred(open) = source {
        return Ok(PreparedCandidateInput::Stream(open));
    }
    read_candidate_source_with_progress(
        candidate,
        source,
        read_limit,
        coordinator.context.cancel_token,
        |bytes_read| {
            coordinator
                .progress
                .report_read_progress(capability, candidate, bytes_read, read_limit);
        },
    )
    .map(PreparedCandidateInput::Bytes)
}

pub(super) fn ready_deferred(
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    warning: String,
) -> PreparedWork<PreparedCandidate, CandidateCompletion> {
    PreparedWork::Ready(CandidateCompletion {
        candidate,
        capability,
        kind: CandidateCompletionKind::Deferred(warning),
    })
}

fn ready_capability_limit(
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    warning: String,
) -> PreparedWork<PreparedCandidate, CandidateCompletion> {
    PreparedWork::Ready(CandidateCompletion {
        candidate,
        capability,
        kind: CandidateCompletionKind::capability_limit(warning),
    })
}
