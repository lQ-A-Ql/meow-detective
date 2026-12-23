use super::{RandomState, RegistrationReferenceFilter, WORDS};
use crate::{repositories::EvidenceLineageRepo, CaseWriteSession};
use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};

#[test]
fn archive_reference_filter_has_no_false_negatives_for_multiple_archives() {
    let mut filter = RegistrationReferenceFilter {
        case: "case".into(),
        source: "source".into(),
        revision: 1,
        registrations: Vec::new(),
        hasher: RandomState::new(),
        words: vec![0; WORDS],
    };
    for kind in ["namespace", "native-processing"] {
        for i in 0..62_000 {
            filter.remember(&format!("{kind}-{i}"));
        }
    }
    for kind in ["namespace", "native-processing"] {
        for i in 0..62_000 {
            assert!(!filter.missing(&format!("{kind}-{i}")));
        }
    }
    let excluded = (0..10_000)
        .filter(|i| filter.missing(&format!("absent-{i}")))
        .count();
    assert!(excluded > 9_800, "{excluded} absent IDs filtered");
    assert_eq!(filter.words.len(), WORDS);
}

#[test]
fn parent_proof_cannot_use_a_negative_from_another_revision() {
    let filter = RegistrationReferenceFilter {
        case: "case".into(),
        source: "source".into(),
        revision: 1,
        registrations: Vec::new(),
        hasher: RandomState::new(),
        words: vec![0; WORDS],
    };
    let session = CaseWriteSession::open_in_memory().unwrap();
    let repo = EvidenceLineageRepo::new(&session);
    let parent = |revision| {
        EvidenceRef::file(
            GenerationRef::new(
                SourceRevisionRef {
                    case_id: "case".into(),
                    source_id: "source".into(),
                    revision,
                },
                "a".repeat(64),
            )
            .unwrap(),
            FileEntryId("file".into()),
        )
        .unwrap()
    };
    let current = parent(1);
    assert!(!filter
        .proves_parent(&repo, &current, &current.canonical_id().unwrap())
        .unwrap());
    let other = parent(2);
    assert!(matches!(
        filter.proves_parent(&repo, &other, &other.canonical_id().unwrap()),
        Err(crate::repositories::LineageRepoError::Binding(
            "archive parent scope"
        ))
    ));
}
