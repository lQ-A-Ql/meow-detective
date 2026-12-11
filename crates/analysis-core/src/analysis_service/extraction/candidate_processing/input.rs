use super::*;

pub(super) struct PreparedCandidate {
    pub(super) candidate: EvidenceCandidate,
    pub(super) capability: AnalysisCapability,
    pub(super) input: PreparedCandidateInput,
}

pub(super) enum PreparedCandidateInput {
    Registry,
    Bytes(Vec<u8>),
    Extraction(ExtractionOutcome),
    Browser {
        primary: Vec<u8>,
        companions: Vec<ArtifactCompanion>,
    },
    Plugin {
        primary: Vec<u8>,
        companions: Vec<ArtifactCompanion>,
    },
    Stream(Box<dyn FnOnce() -> CandidateReadResult + Send>),
    Deferred {
        primary: Box<dyn FnOnce() -> CandidateReadResult + Send>,
        companions: Vec<(
            EvidenceCandidate,
            Box<dyn FnOnce() -> CandidateReadResult + Send>,
        )>,
    },
}
