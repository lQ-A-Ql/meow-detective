use super::{HistoricalReferenceKeys, RegistrationReferenceFilter, WORDS};
use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::SourceRevisionRef,
    FileEntryId,
};

#[test]
fn archive_reference_filter_has_no_false_negatives_for_multiple_archives() {
    let mut filter = RegistrationReferenceFilter {
        scope: SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: 1,
        },
        registrations: Vec::new(),
        keys: HistoricalReferenceKeys::default().into(),
    };
    for kind in ["namespace", "native-processing"] {
        for i in 0..62_000 {
            std::rc::Rc::get_mut(&mut filter.keys)
                .unwrap()
                .remember(&filter.scope, &format!("{kind}-{i}"));
        }
    }
    for kind in ["namespace", "native-processing"] {
        for i in 0..62_000 {
            assert!(!filter.keys.missing(&filter.scope, &format!("{kind}-{i}")));
        }
    }
    let excluded = (0..10_000)
        .filter(|i| filter.keys.missing(&filter.scope, &format!("absent-{i}")))
        .count();
    assert!(excluded > 9_800, "{excluded} absent IDs filtered");
    assert_eq!(filter.keys.words.len(), WORDS);
}

#[test]
fn parent_proof_cannot_use_a_negative_from_another_revision() {
    let filter = RegistrationReferenceFilter {
        scope: SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: 1,
        },
        registrations: Vec::new(),
        keys: HistoricalReferenceKeys::default().into(),
    };
    let mut lookup = |_: &str| panic!("negative or unbound parent must not reach the locator");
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
        .proves_parent(&mut lookup, &current, &current.canonical_id().unwrap())
        .unwrap());
    let other = parent(2);
    assert!(matches!(
        filter.proves_parent(&mut lookup, &other, &other.canonical_id().unwrap()),
        Err(crate::repositories::LineageRepoError::Binding(
            "archive parent scope"
        ))
    ));
}
