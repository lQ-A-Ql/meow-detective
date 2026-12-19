use super::*;
use crate::analysis_service::extraction::scheduler::RetainedResult;

fn candidate() -> EvidenceCandidate {
    EvidenceCandidate {
        file_id: domain::FileEntryId(String::with_capacity(128)),
        data_source_id: String::with_capacity(256),
        partition_index: None,
        path: String::with_capacity(512),
        size: 1,
        encrypted: false,
        content_identity: String::with_capacity(64),
        companions: Vec::with_capacity(4),
        evidence_kind: String::with_capacity(32),
        parser: String::with_capacity(32),
        category: String::with_capacity(32),
        modified_at: None,
    }
}

#[test]
fn candidate_owned_metadata_counts_unused_companion_capacity() {
    let candidate = candidate();
    assert_eq!(
        candidate_bytes(&candidate),
        128 + 256 + 512 + 64 + 32 + 32 + 32 + vector_bytes(&candidate.companions)
    );
    assert!(vector_bytes(&candidate.companions) >= 4 * 3 * std::mem::size_of::<String>());
}

#[test]
fn prepared_bytes_and_ready_summaries_count_capacity_not_length() {
    let prepared = super::super::PreparedCandidate {
        candidate: candidate(),
        capability: crate::analysis_service::capability::find_capability("BrowserHistory").unwrap(),
        input: super::super::PreparedCandidateInput::Bytes(Vec::with_capacity(8192)),
    };
    assert_eq!(
        prepared.retained_bytes(),
        std::mem::size_of_val(&prepared) + candidate_bytes(&prepared.candidate) + 8192
    );
    let warnings = Vec::<String>::with_capacity(20);
    assert_eq!(strings(&warnings), 20 * std::mem::size_of::<String>());
}
