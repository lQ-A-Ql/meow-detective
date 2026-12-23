use super::{RandomState, RegistrationReferenceFilter, WORDS};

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
