use super::{Fingerprints, MAX_FINGERPRINTS};

#[test]
fn large_archive_filters_misses_up_to_the_first_omitted_fingerprint() {
    let mut fingerprints = Fingerprints::for_records(600_000);
    let entries = MAX_FINGERPRINTS as u64;
    for entry in 0..600_000 {
        fingerprints.remember(entry);
    }
    assert!(!fingerprints.excludes(599_999));
    assert!(fingerprints.excludes(entries));

    for entry in 600_000..entries {
        fingerprints.remember(entry);
    }
    fingerprints.remember(0);
    assert!(fingerprints.excludes(entries));

    fingerprints.remember(entries);
    assert_eq!(fingerprints.entries.len(), MAX_FINGERPRINTS);
    assert!(!fingerprints.excludes(entries));
    assert!(!fingerprints.excludes(entries + 1));
}
