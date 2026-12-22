use super::*;
use crate::analysis_service::extraction::{
    reader::{read_exact_candidate_source, CandidateExtractionError, CandidateSource},
    scheduler::{run_bounded_ordered, ExtractionSchedulingPolicy, PreparedWork},
};

const UNIT_BYTES: usize = 1024 * 1024;
const UNIT_SET_BYTES: usize = 32 * UNIT_BYTES;

pub(super) struct UnitInputs {
    pub bytes: BTreeMap<String, Vec<u8>>,
    errors: BTreeMap<String, String>,
    total: usize,
    // Same scheduler leases follow retained byte/error values until this cache
    // drops; apply is not the end of their ownership.
    leases: Vec<super::super::scheduler::PayloadLease>,
}

struct InputResult {
    path: String,
    result: Result<Vec<u8>, CandidateExtractionError>,
    lease: Option<super::super::scheduler::PayloadLease>,
}

fn open_error(error: evidence_access::file_service::FileServiceError) -> CandidateExtractionError {
    CandidateExtractionError::resource(&error)
        .unwrap_or_else(|| CandidateExtractionError::Warning(error.to_string()))
}

impl super::super::scheduler::RetainedResult for InputResult {
    fn retain_lease(
        &mut self,
        lease: super::super::scheduler::PayloadLease,
    ) -> Option<super::super::scheduler::PayloadLease> {
        self.lease = Some(lease);
        None
    }

    fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.path.capacity()
            + match &self.result {
                Ok(bytes) => bytes.capacity(),
                Err(
                    CandidateExtractionError::Warning(reason)
                    | CandidateExtractionError::CorruptInput(reason),
                ) => reason.capacity(),
                Err(
                    CandidateExtractionError::Cancelled | CandidateExtractionError::Resource(_),
                ) => 0,
            }
    }
}

type Open = Box<dyn FnOnce() -> CandidateReadResult + Send>;
type InputTask = (String, EvidenceCandidate, Open);

impl super::super::scheduler::RetainedResult for InputTask {
    fn scheduling_bytes(&self, estimated_buffer_bytes: usize) -> usize {
        self.retained_bytes().saturating_add(estimated_buffer_bytes)
    }

    fn retained_bytes(&self) -> usize {
        let candidate = &self.1;
        std::mem::size_of::<Self>()
            + self.0.capacity()
            + candidate.file_id.0.capacity()
            + candidate.data_source_id.capacity()
            + candidate.path.capacity()
            + candidate.content_identity.capacity()
            + candidate.evidence_kind.capacity()
            + candidate.parser.capacity()
            + candidate.category.capacity()
    }
}

pub(super) fn prepare(
    rows: &BTreeMap<String, SystemdCatalogRow>,
    cancel: &AtomicBool,
    read: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    max_workers: Option<usize>,
) -> Result<UnitInputs, AnalysisServiceError> {
    validate_unit_set(rows, cancel)?;
    let mut inputs = UnitInputs {
        bytes: BTreeMap::new(),
        errors: BTreeMap::new(),
        total: 0,
        leases: Vec::new(),
    };
    let mut coordinator = (&mut inputs, read);
    run_bounded_ordered(
        rows.iter(),
        ExtractionSchedulingPolicy::for_current_process(max_workers),
        &mut coordinator,
        || ensure_not_cancelled(cancel),
        |error| AnalysisServiceError::Io(error.into_io()),
        |(_, row)| if readable(row) { row.size as usize } else { 0 },
        |(_, read), (path, row)| {
            ensure_not_cancelled(cancel)?;
            let candidate = reader_candidate(row);
            if !readable(row) {
                return Ok(PreparedWork::Ready(InputResult {
                    lease: None,
                    path: path.clone(),
                    result: Err(CandidateExtractionError::Warning(
                        "unit dependency is unreadable or exceeds limit".into(),
                    )),
                }));
            }
            let source = match read(&candidate, UNIT_BYTES + 1) {
                Ok(source) => source,
                Err(error) => {
                    return Ok(PreparedWork::Ready(InputResult {
                        lease: None,
                        path: path.clone(),
                        result: Err(open_error(error)),
                    }))
                }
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
                lease: None,
                path,
                result: Err(open_error(error)),
            },
        },
        |(inputs, _), mut input| {
            if let Some(lease) = input.lease.take() {
                inputs.leases.push(lease);
            }
            match input.result {
                Ok(bytes) => {
                    inputs.total = inputs.total.checked_add(bytes.capacity()).ok_or_else(|| {
                        AnalysisServiceError::Unsupported("systemd input size overflow".into())
                    })?;
                    if inputs.total > UNIT_SET_BYTES {
                        return Err(unit_set_limit());
                    }
                    inputs.bytes.insert(input.path, bytes);
                }
                Err(CandidateExtractionError::Cancelled) => {
                    return Err(AnalysisServiceError::Cancelled)
                }
                Err(CandidateExtractionError::Resource(resource)) => {
                    return Err(AnalysisServiceError::Io(resource.into_io()))
                }
                Err(
                    CandidateExtractionError::Warning(reason)
                    | CandidateExtractionError::CorruptInput(reason),
                ) => {
                    if !rows.get(&input.path).is_some_and(|row| !readable(row)) {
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

fn readable(row: &SystemdCatalogRow) -> bool {
    !row.encrypted && row.size <= UNIT_BYTES as u64
}

fn validate_unit_set(
    rows: &BTreeMap<String, SystemdCatalogRow>,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    ensure_not_cancelled(cancel)?;
    let mut planned = 0usize;
    for row in rows.values() {
        ensure_not_cancelled(cancel)?;
        if readable(row) {
            planned = planned.saturating_add(row.size as usize);
            if planned > UNIT_SET_BYTES {
                return Err(unit_set_limit());
            }
        }
    }
    Ok(())
}

fn unit_set_limit() -> AnalysisServiceError {
    AnalysisServiceError::Unsupported("systemd input set exceeds the 32 MiB budget".into())
}

fn load(
    path: String,
    candidate: EvidenceCandidate,
    source: CandidateSource,
    cancel: &AtomicBool,
) -> InputResult {
    let result = read_exact_candidate_source(&candidate, source, UNIT_BYTES, cancel, |_| {});
    InputResult {
        path,
        result,
        lease: None,
    }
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
