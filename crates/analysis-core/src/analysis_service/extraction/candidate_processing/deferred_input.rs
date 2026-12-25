use super::*;

type Open = Box<dyn FnOnce() -> CandidateReadResult + Send>;
type CompanionInputs = Vec<(EvidenceCandidate, Open)>;

pub(super) fn prepare<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    primary: Open,
) -> Result<PreparedWork<PreparedCandidate, CandidateCompletion>, AnalysisServiceError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let mut companions = Vec::with_capacity(candidate.companions.len());
    let mut captured_capacity_extra = 0usize;
    for companion in &candidate.companions {
        let input = EvidenceCandidate {
            file_id: companion.file_id.clone(),
            data_source_id: candidate.data_source_id.clone(),
            partition_index: candidate.partition_index,
            path: companion.path.clone(),
            size: companion.size,
            catalog_confirms_empty: false,
            encrypted: companion.encrypted,
            content_identity: companion.content_identity.clone(),
            companions: Vec::new(),
            evidence_kind: candidate.evidence_kind.clone(),
            parser: candidate.parser.clone(),
            category: candidate.category.clone(),
            modified_at: candidate.modified_at,
        };
        let limit = companion_limit(&input, capability);
        if input.encrypted || input.size > limit as u64 {
            return Ok(super::result::ready_warning(
                candidate,
                capability,
                "companion input is encrypted or exceeds its byte limit".into(),
            ));
        }
        let source = match (coordinator.file_reader)(&input, limit.saturating_add(1)) {
            Ok(source) => source,
            Err(error) => {
                if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
                    return Err(AnalysisServiceError::Io((*resource).into_io()));
                }
                return Ok(super::result::ready_warning(
                    candidate,
                    capability,
                    error.to_string(),
                ));
            }
        };
        let open: Open = match source {
            CandidateSource::Deferred(open) => open,
            source => {
                let bytes = match super::super::reader::read_candidate_source_with_progress(
                    &input,
                    source,
                    limit.saturating_add(1),
                    coordinator.context.cancel_token,
                    |_| {},
                ) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        return super::result::ready_read_error(candidate, capability, error)
                    }
                };
                capture_bytes(bytes, input.size, &mut captured_capacity_extra)
            }
        };
        companions.push((input, open));
    }
    let weight_bytes = source_preparation::estimated_input_weight(&CandidateWorkItem {
        candidate: candidate.clone(),
        capability,
    })
    .saturating_add(captured_capacity_extra);
    Ok(PreparedWork::Parallel {
        input: PreparedCandidate {
            candidate,
            capability,
            input: PreparedCandidateInput::Deferred {
                primary,
                companions,
            },
        },
        weight_bytes,
    })
}

fn capture_bytes(bytes: Vec<u8>, catalog_size: u64, extra: &mut usize) -> Open {
    // The Vec becomes opaque after capture. Replace its catalog-sized estimate
    // with actual capacity, without charging the same data a second time.
    *extra = extra.saturating_add(
        bytes
            .capacity()
            .saturating_sub(usize::try_from(catalog_size).unwrap_or(usize::MAX)),
    );
    Box::new(move || Ok(CandidateSource::Bytes(bytes)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn parse(
    candidate: &EvidenceCandidate,
    capability: AnalysisCapability,
    primary: Open,
    inputs: CompanionInputs,
    browser: &BrowserPreloadContext,
    plugins: &[&PluginExtractor],
    output: &StreamingGeneration,
    log_time: &LinuxLogTimeContext,
    cancel: &AtomicBool,
) -> CandidateCompletionKind {
    let loaded = (|| -> Result<_, CandidateExtractionError> {
        let limit = source_preparation::candidate_read_limit(candidate, capability);
        let primary = read(candidate, primary, limit, cancel)?;
        let mut companions = Vec::with_capacity(inputs.len());
        for (input, open) in inputs {
            let data = read(&input, open, companion_limit(&input, capability), cancel)?;
            companions.push(ArtifactCompanion {
                file_id: input.file_id,
                file_path: input.path,
                data,
            });
        }
        Ok((primary, companions))
    })();
    let (primary, companions) = match loaded {
        Ok(loaded) => loaded,
        Err(CandidateExtractionError::Cancelled) => return CandidateCompletionKind::Cancelled,
        Err(CandidateExtractionError::Resource(resource)) => {
            return CandidateCompletionKind::Failed(AnalysisServiceError::Io(resource.into_io()))
        }
        Err(CandidateExtractionError::CorruptInput(reason)) => {
            return CandidateCompletionKind::corrupt_input(reason)
        }
        Err(CandidateExtractionError::Warning(reason)) => {
            return CandidateCompletionKind::Deferred(reason)
        }
    };
    if capability.key == PLUGIN_CAPABILITY_KEY {
        return completion::persist_plugin(
            candidate,
            &primary,
            &companions,
            plugins,
            log_time,
            output,
        );
    }
    super::browser_preparation::parse(candidate, &primary, &companions, browser, output, cancel)
}

fn read(
    candidate: &EvidenceCandidate,
    open: Open,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, CandidateExtractionError> {
    let source = open().map_err(|error| {
        if let Some(resource) = CandidateExtractionError::resource(&error) {
            return resource;
        }
        if super::super::reader::corrupt_read(&error) {
            CandidateExtractionError::CorruptInput(error.to_string())
        } else {
            CandidateExtractionError::Warning(error.to_string())
        }
    })?;
    let bytes = super::super::reader::read_candidate_source_with_progress(
        candidate,
        source,
        limit.saturating_add(1),
        cancel,
        |_| {},
    )?;
    if bytes.len() as u64 != candidate.size {
        return Err(CandidateExtractionError::CorruptInput(
            "candidate input length changed".into(),
        ));
    }
    Ok(bytes)
}

fn companion_limit(candidate: &EvidenceCandidate, capability: AnalysisCapability) -> usize {
    if capability.key == PLUGIN_CAPABILITY_KEY {
        128 * 1024 * 1024
    } else if candidate.path.to_ascii_lowercase().ends_with("-wal") {
        artifacts_browser::sqlite::MAX_WAL_BYTES
    } else {
        8 * 1024 * 1024
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/extraction/deferred_input.rs"]
mod tests;
