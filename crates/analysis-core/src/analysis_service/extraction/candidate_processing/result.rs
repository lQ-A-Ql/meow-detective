use super::{
    AnalysisCapability, AnalysisServiceError, EvidenceCandidate, PersistedExtractionOutcome,
};
use crate::analysis_service::extraction::PluginExtractFailure;
use persistence_source::repositories::CompleteAnalysisCandidateScan;

pub(super) struct CandidateCompletion {
    pub(super) candidate: EvidenceCandidate,
    pub(super) capability: AnalysisCapability,
    pub(super) kind: CandidateCompletionKind,
}

pub(super) enum CandidateCompletionKind {
    Persisted {
        observation: PersistedExtractionOutcome,
        plugin_failures: Vec<PluginExtractFailure>,
    },
    Deferred(String),
    InputDiagnostic {
        warning: String,
        diagnostic_counts: domain::analysis_query::AnalysisDiagnosticCountsDto,
    },
    Blocked(String),
    Warning(String),
    ReplayDiagnostic(persistence_source::repositories::DiagnosticAnalysisCandidateScan),
    ReplayClean,
    ReplayComplete(CompleteAnalysisCandidateScan),
    Failed(AnalysisServiceError),
    Cancelled,
}

fn strings(values: &Vec<String>) -> usize {
    values.capacity() * std::mem::size_of::<String>()
        + values.iter().map(String::capacity).sum::<usize>()
}

fn candidate_bytes(candidate: &EvidenceCandidate) -> usize {
    candidate.path.capacity()
        + candidate.content_identity.capacity()
        + candidate.file_id.0.capacity()
        + candidate.data_source_id.capacity()
        + candidate.evidence_kind.capacity()
        + candidate.parser.capacity()
        + candidate.category.capacity()
        + vector_bytes(&candidate.companions)
        + candidate
            .companions
            .iter()
            .map(|companion| {
                companion.file_id.0.capacity()
                    + companion.path.capacity()
                    + companion.content_identity.capacity()
            })
            .sum::<usize>()
}

impl super::super::scheduler::RetainedResult for CandidateCompletion {
    fn retained_bytes(&self) -> usize {
        let result = match &self.kind {
            CandidateCompletionKind::Persisted {
                observation,
                plugin_failures,
            } => {
                strings(&observation.warnings)
                    + observation.output_digest.capacity()
                    + plugin_failures
                        .iter()
                        .map(|failure| {
                            failure.plugin_id.capacity()
                                + failure.source_path.capacity()
                                + failure.error.capacity()
                        })
                        .sum::<usize>()
                    + plugin_failures.capacity() * std::mem::size_of::<PluginExtractFailure>()
            }
            CandidateCompletionKind::Deferred(reason)
            | CandidateCompletionKind::Warning(reason)
            | CandidateCompletionKind::Blocked(reason)
            | CandidateCompletionKind::InputDiagnostic {
                warning: reason, ..
            } => reason.capacity(),
            CandidateCompletionKind::ReplayDiagnostic(result) => {
                strings(&result.warnings)
                    + result.source_object_id.capacity()
                    + result.capability_key.capacity()
                    + result.extractor_version.capacity()
                    + result.content_identity.capacity()
            }
            CandidateCompletionKind::ReplayComplete(result) => {
                strings(&result.warnings)
                    + result.source_object_id.capacity()
                    + result.capability_key.capacity()
                    + result.extractor_version.capacity()
                    + result.content_identity.capacity()
                    + result.output_digest.capacity()
            }
            CandidateCompletionKind::Failed(error) => error_bytes(error),
            _ => 0,
        };
        std::mem::size_of::<Self>() + candidate_bytes(&self.candidate) + result
    }
}

fn vector_bytes<T>(values: &Vec<T>) -> usize {
    values.capacity() * std::mem::size_of::<T>()
}

fn error_bytes(error: &AnalysisServiceError) -> usize {
    match error {
        AnalysisServiceError::Read(value)
        | AnalysisServiceError::Extraction(value)
        | AnalysisServiceError::CorruptInput(value)
        | AnalysisServiceError::InvalidInput(value)
        | AnalysisServiceError::Unsupported(value)
        | AnalysisServiceError::Other(value)
        | AnalysisServiceError::NotFound(_, value) => value.capacity(),
        // Opaque external errors have no capacity API; retain a conservative
        // bounded diagnostic allowance, rather than treating them as handles.
        AnalysisServiceError::Cancelled | AnalysisServiceError::ResultRetired => 0,
        _ => 4096,
    }
}

impl super::super::scheduler::RetainedResult for super::PreparedCandidate {
    fn scheduling_bytes(&self, estimated_buffer_bytes: usize) -> usize {
        use super::PreparedCandidateInput as Input;
        match &self.input {
            // Here retained_bytes counts only owned wrappers/metadata. The
            // known capture/read buffer is separate, not an alternative bound.
            Input::Deferred { .. } | Input::Stream(_) => {
                self.retained_bytes().saturating_add(estimated_buffer_bytes)
            }
            _ => self.retained_bytes().max(estimated_buffer_bytes),
        }
    }

    fn retained_bytes(&self) -> usize {
        use super::PreparedCandidateInput as Input;
        let input = match &self.input {
            Input::Registry => 0,
            Input::Bytes(bytes) => bytes.capacity(),
            Input::Extraction(outcome) => outcome_bytes(outcome),
            Input::Browser {
                primary,
                companions,
            }
            | Input::Plugin {
                primary,
                companions,
            } => {
                primary.capacity()
                    + vector_bytes(companions)
                    + companions
                        .iter()
                        .map(|companion| {
                            companion.file_id.0.capacity()
                                + companion.file_path.capacity()
                                + companion.data.capacity()
                        })
                        .sum::<usize>()
            }
            // Closure captures are opaque. Their read working-set estimate is
            // supplied by PreparedWork::weight_bytes; count wrapper storage too.
            Input::Stream(_) => std::mem::size_of::<usize>() * 2,
            Input::Deferred { companions, .. } => {
                std::mem::size_of::<usize>() * 2
                    + vector_bytes(companions)
                    + companions
                        .iter()
                        .map(|(candidate, _)| {
                            candidate_bytes(candidate) + std::mem::size_of::<usize>() * 2
                        })
                        .sum::<usize>()
            }
        };
        std::mem::size_of::<Self>() + candidate_bytes(&self.candidate) + input
    }
}

fn json_bytes(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::String(value) => value.capacity(),
        serde_json::Value::Array(values) => {
            vector_bytes(values) + values.iter().map(json_bytes).sum::<usize>()
        }
        serde_json::Value::Object(values) => values
            .iter()
            .map(|(key, value)| {
                key.capacity()
                    + json_bytes(value)
                    + std::mem::size_of::<(String, serde_json::Value)>()
                    + 4 * std::mem::size_of::<usize>()
            })
            .sum(),
        _ => 0,
    }
}

fn attrs_bytes(values: &std::collections::BTreeMap<String, serde_json::Value>) -> usize {
    values
        .iter()
        .map(|(key, value)| {
            key.capacity()
                + json_bytes(value)
                + std::mem::size_of::<(String, serde_json::Value)>()
                + 4 * std::mem::size_of::<usize>()
        })
        .sum()
}

fn outcome_bytes(outcome: &super::ExtractionOutcome) -> usize {
    let optional = |value: &Option<String>| value.as_ref().map_or(0, String::capacity);
    vector_bytes(&outcome.artifacts)
        + vector_bytes(&outcome.timeline_events)
        + strings(&outcome.warnings)
        + outcome
            .artifacts
            .iter()
            .map(|artifact| {
                artifact.id.0.capacity()
                    + artifact.family.capacity()
                    + artifact.title.capacity()
                    + artifact.summary.capacity()
                    + artifact
                        .source_object_id
                        .as_ref()
                        .map_or(0, |id| id.0.capacity())
                    + optional(&artifact.extractor_id)
                    + optional(&artifact.extractor_version)
                    + optional(&artifact.source_attribution)
                    + attrs_bytes(&artifact.attrs)
            })
            .sum::<usize>()
        + outcome
            .timeline_events
            .iter()
            .map(|event| {
                event.id.0.capacity()
                    + event.source_object_id.capacity()
                    + event.event_type.capacity()
                    + event.title.capacity()
                    + event.description.capacity()
                    + optional(&event.parser_id)
                    + optional(&event.parser_version)
                    + optional(&event.source_attribution)
                    + attrs_bytes(&event.attrs)
            })
            .sum::<usize>()
}

impl CandidateCompletionKind {
    pub(super) fn corrupt_input(warning: String) -> Self {
        Self::InputDiagnostic {
            warning,
            diagnostic_counts: domain::analysis_query::AnalysisDiagnosticCountsDto {
                corrupt_inputs: 1,
                ..Default::default()
            },
        }
    }

    pub(super) fn capability_limit(warning: String) -> Self {
        Self::InputDiagnostic {
            warning,
            diagnostic_counts: domain::analysis_query::AnalysisDiagnosticCountsDto {
                capability_limits: 1,
                ..Default::default()
            },
        }
    }
}

pub(super) fn ready_corrupt_input(
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    warning: String,
) -> super::PreparedWork<super::PreparedCandidate, CandidateCompletion> {
    super::PreparedWork::Ready(CandidateCompletion {
        candidate,
        capability,
        kind: CandidateCompletionKind::corrupt_input(warning),
    })
}

pub(super) fn ready_read_error(
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    error: super::CandidateExtractionError,
) -> Result<super::PreparedWork<super::PreparedCandidate, CandidateCompletion>, AnalysisServiceError>
{
    match error {
        super::CandidateExtractionError::Warning(warning) => {
            Ok(ready_warning(candidate, capability, warning))
        }
        super::CandidateExtractionError::CorruptInput(reason) => {
            Ok(ready_corrupt_input(candidate, capability, reason))
        }
        super::CandidateExtractionError::Cancelled => Err(AnalysisServiceError::Cancelled),
        super::CandidateExtractionError::Resource(resource) => {
            Err(AnalysisServiceError::Io(resource.into_io()))
        }
    }
}

pub(super) fn ready_warning(
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    warning: String,
) -> super::PreparedWork<super::PreparedCandidate, CandidateCompletion> {
    super::PreparedWork::Ready(CandidateCompletion {
        candidate,
        capability,
        kind: CandidateCompletionKind::Warning(warning),
    })
}

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/extraction/candidate_result.rs"]
mod tests;
