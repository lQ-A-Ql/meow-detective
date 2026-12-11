use super::*;
use crate::analysis_service::extraction::{
    reader::{read_candidate_source_with_progress, CandidateExtractionError, CandidateSource},
    scheduler::{run_bounded_ordered, ExtractionSchedulingPolicy, PreparedWork},
};

pub(super) struct UnitInputs {
    pub bytes: BTreeMap<String, Vec<u8>>,
    errors: BTreeMap<String, String>,
    total: usize,
}

struct InputResult {
    path: String,
    result: Result<Vec<u8>, CandidateExtractionError>,
}

impl super::super::scheduler::RetainedResult for InputResult {
    fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.path.capacity()
            + match &self.result {
                Ok(bytes) => bytes.capacity(),
                Err(
                    CandidateExtractionError::Warning(reason)
                    | CandidateExtractionError::CorruptInput(reason),
                ) => reason.capacity(),
                Err(CandidateExtractionError::Cancelled) => 0,
            }
    }
}

type Open = Box<dyn FnOnce() -> CandidateReadResult + Send>;

pub(super) fn prepare(
    rows: &BTreeMap<String, SystemdCatalogRow>,
    cancel: &AtomicBool,
    read: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    max_workers: Option<usize>,
) -> Result<UnitInputs, AnalysisServiceError> {
    let mut inputs = UnitInputs {
        bytes: BTreeMap::new(),
        errors: BTreeMap::new(),
        total: 0,
    };
    let mut coordinator = (&mut inputs, read);
    run_bounded_ordered(
        rows.iter(),
        ExtractionSchedulingPolicy::for_current_process(max_workers),
        &mut coordinator,
        |(_, row)| row.size.min(1024 * 1024) as usize,
        |(_, read), (path, row)| {
            ensure_not_cancelled(cancel)?;
            let candidate = reader_candidate(row);
            if row.encrypted || row.size > 1024 * 1024 {
                return Ok(PreparedWork::Ready(InputResult {
                    path: path.clone(),
                    result: Err(CandidateExtractionError::Warning(
                        "unit dependency is unreadable or exceeds limit".into(),
                    )),
                }));
            }
            let source = match read(&candidate, 1024 * 1024 + 1) {
                Ok(source) => source,
                Err(error) => return Err(AnalysisServiceError::Read(format!("{path}: {error}"))),
            };
            if let CandidateSource::Deferred(open) = source {
                return Ok(PreparedWork::Parallel {
                    input: (path.clone(), candidate, open),
                    weight_bytes: row.size as usize,
                });
            }
            Ok(PreparedWork::Ready(load(
                path.clone(),
                candidate,
                source,
                cancel,
            )))
        },
        |(path, candidate, open): (String, EvidenceCandidate, Open)| match open() {
            Ok(source) => load(path, candidate, source, cancel),
            Err(error) => InputResult {
                path,
                result: Err(CandidateExtractionError::Warning(error.to_string())),
            },
        },
        |(inputs, _), input| {
            match input.result {
                Ok(bytes) => {
                    inputs.total = inputs.total.checked_add(bytes.len()).ok_or_else(|| {
                        AnalysisServiceError::Unsupported("systemd input size overflow".into())
                    })?;
                    if inputs.total > 32 * 1024 * 1024 {
                        return Err(AnalysisServiceError::Unsupported(
                            "systemd input set exceeds the 32 MiB budget".into(),
                        ));
                    }
                    inputs.bytes.insert(input.path, bytes);
                }
                Err(CandidateExtractionError::Cancelled) => {
                    return Err(AnalysisServiceError::Cancelled)
                }
                Err(
                    CandidateExtractionError::Warning(reason)
                    | CandidateExtractionError::CorruptInput(reason),
                ) => {
                    if !rows
                        .get(&input.path)
                        .is_some_and(|row| row.encrypted || row.size > 1024 * 1024)
                    {
                        return Err(AnalysisServiceError::Read(format!(
                            "{}: {reason}",
                            input.path
                        )));
                    }
                    inputs.errors.insert(input.path, reason);
                }
            }
            Ok(())
        },
        |_, reason| Some(AnalysisServiceError::Extraction(reason)),
        |_| {},
    )?;
    Ok(inputs)
}

fn load(
    path: String,
    candidate: EvidenceCandidate,
    source: CandidateSource,
    cancel: &AtomicBool,
) -> InputResult {
    let result =
        read_candidate_source_with_progress(&candidate, source, 1024 * 1024 + 1, cancel, |_| {})
            .and_then(|bytes| {
                if bytes.len() as u64 == candidate.size {
                    Ok(bytes)
                } else {
                    Err(CandidateExtractionError::CorruptInput(
                        "unit dependency length changed or was truncated".into(),
                    ))
                }
            });
    InputResult { path, result }
}

impl UnitInputs {
    pub(super) fn read(&self, path: &str, maximum: usize) -> Result<Vec<u8>, LinuxArtifactError> {
        if let Some(reason) = self.errors.get(path) {
            return Err(parse_error(reason));
        }
        let bytes = self
            .bytes
            .get(path)
            .ok_or_else(|| parse_error("unit dependency is outside the source catalog"))?;
        Ok(bytes[..bytes.len().min(maximum)].to_vec())
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/extraction/systemd_inputs.rs"]
mod tests;
