use super::super::browser::is_sqlite_path;
use super::*;

pub(super) fn parse(
    candidate: &EvidenceCandidate,
    primary: &[u8],
    companions: &[ArtifactCompanion],
    preload: &BrowserPreloadContext,
    output: &StreamingGeneration,
    cancel: &AtomicBool,
) -> CandidateCompletionKind {
    match super::super::browser::persistence::persist_worker(
        output, candidate, primary, companions, preload, cancel,
    ) {
        Ok(observation) => CandidateCompletionKind::Persisted {
            observation,
            plugin_failures: Vec::new(),
        },
        Err(AnalysisServiceError::Cancelled) => CandidateCompletionKind::Cancelled,
        Err(error) => CandidateCompletionKind::Failed(error),
    }
}

pub(super) fn prepare<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    bytes: Vec<u8>,
) -> Result<PreparedWork<PreparedCandidate, CandidateCompletion>, AnalysisServiceError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    if !is_sqlite_path(&candidate.path) {
        unreachable!("only SQLite browser artifacts are prepared here");
    }
    if bytes.len() as u64 != candidate.size {
        return Ok(source_preparation::ready_deferred(
            candidate,
            capability,
            "browser database input was truncated".into(),
        ));
    }
    let companions = match read_companions(coordinator, &candidate, capability) {
        Ok(companions) => companions,
        Err(CandidateExtractionError::Warning(warning)) => {
            return Ok(source_preparation::ready_deferred(
                candidate, capability, warning,
            ))
        }
        Err(CandidateExtractionError::CorruptInput(reason)) => {
            return Ok(super::result::ready_corrupt_input(
                candidate, capability, reason,
            ))
        }
        Err(CandidateExtractionError::Cancelled) => return Err(AnalysisServiceError::Cancelled),
        Err(CandidateExtractionError::Resource(resource)) => {
            return Err(AnalysisServiceError::Io(resource.into_io()));
        }
    };
    let weight_bytes = bytes.len().saturating_add(
        companions
            .iter()
            .map(|companion| companion.data.len())
            .sum::<usize>(),
    );
    Ok(PreparedWork::Parallel {
        input: PreparedCandidate {
            candidate,
            capability,
            input: PreparedCandidateInput::Browser {
                primary: bytes,
                companions,
            },
        },
        weight_bytes,
    })
}

fn read_companions<F>(
    coordinator: &mut CandidateCoordinator<'_, '_, '_, F>,
    primary: &EvidenceCandidate,
    capability: AnalysisCapability,
) -> Result<Vec<ArtifactCompanion>, CandidateExtractionError>
where
    F: FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
{
    let mut loaded = Vec::with_capacity(primary.companions.len());
    for companion in &primary.companions {
        let limit = if companion.path.to_ascii_lowercase().ends_with("-wal") {
            artifacts_browser::sqlite::MAX_WAL_BYTES
        } else {
            8 * 1024 * 1024
        };
        if companion.encrypted || companion.size > limit as u64 {
            return Err(CandidateExtractionError::Warning(
                "browser companion is encrypted or exceeds the byte limit".into(),
            ));
        }
        let candidate = EvidenceCandidate {
            file_id: companion.file_id.clone(),
            data_source_id: primary.data_source_id.clone(),
            partition_index: primary.partition_index,
            path: companion.path.clone(),
            size: companion.size,
            catalog_confirms_empty: false,
            encrypted: companion.encrypted,
            content_identity: companion.content_identity.clone(),
            companions: Vec::new(),
            evidence_kind: "browser-companion".into(),
            parser: primary.parser.clone(),
            category: primary.category.clone(),
            modified_at: primary.modified_at,
        };
        let data = read_candidate_bytes_with_progress(
            &candidate,
            limit + 1,
            coordinator.context.cancel_token,
            coordinator.file_reader,
            |_| {},
        )?;
        if data.len() as u64 != companion.size {
            return Err(CandidateExtractionError::Warning(
                "browser companion input was truncated".into(),
            ));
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
