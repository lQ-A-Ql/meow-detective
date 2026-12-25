use super::*;
use crate::analysis_service::extraction::scheduler::RetainedResult;

fn candidate() -> EvidenceCandidate {
    EvidenceCandidate {
        file_id: domain::FileEntryId(String::with_capacity(128)),
        data_source_id: String::with_capacity(256),
        partition_index: None,
        path: String::with_capacity(512),
        size: 1,
        catalog_confirms_empty: false,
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

#[test]
fn deferred_and_stream_buffers_add_to_owned_metadata_instead_of_max() {
    use super::super::{PreparedCandidate, PreparedCandidateInput as Input};
    let capacity = 2 * 1024 * 1024;
    let mut bytes = Vec::with_capacity(capacity);
    bytes.push(b'#');
    let open = Box::new(move || Ok(super::super::CandidateSource::Bytes(bytes)));
    let mut source = candidate();
    source.path.reserve(512 * 1024);
    let mut prepared = PreparedCandidate {
        candidate: source,
        capability: crate::analysis_service::capability::find_capability("BrowserHistory").unwrap(),
        input: Input::Deferred {
            primary: open,
            companions: Vec::new(),
        },
    };
    let owned = prepared.retained_bytes();
    assert!(owned > 512 * 1024);
    assert_eq!(prepared.scheduling_bytes(capacity), owned + capacity);
    prepared.input = Input::Stream(Box::new(|| {
        Ok(super::super::CandidateSource::Bytes(Vec::new()))
    }));
    assert_eq!(
        prepared.scheduling_bytes(capacity),
        prepared.retained_bytes() + capacity
    );
    prepared.input = Input::Bytes(Vec::with_capacity(capacity));
    assert_eq!(
        prepared.scheduling_bytes(capacity),
        prepared.retained_bytes()
    );
}
