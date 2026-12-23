use super::*;
use domain::{evidence_lineage::GenerationRef, structure::SourceRevisionRef, FileEntryId};

fn file(id: &str) -> EvidenceRef {
    let source = SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 1,
    };
    EvidenceRef::file(
        GenerationRef::new(source, "a".repeat(64)).unwrap(),
        FileEntryId(id.to_owned()),
    )
    .unwrap()
}

#[test]
fn registration_reuses_exact_parent_reads_without_crossing_transaction_scope() {
    let parent = file("file");
    let mut reads = 0;
    for _ in 0..2 {
        let mut memo = RegistrationLookup::new(10);
        for _ in 0..10_000 {
            assert!(memo
                .get(&parent, |_| {
                    reads += 1;
                    Ok(true)
                })
                .unwrap());
        }
    }
    assert_eq!(reads, 2);
}

#[test]
fn registration_does_not_cache_failures_or_exceed_the_entry_cap() {
    let a = file("a");
    let b = file("b");
    let mut memo = RegistrationLookup::new(1);
    assert!(memo
        .get(&a, |_| Err(LineageRepoError::Conflict("reference body")))
        .is_err());
    assert!(memo.get(&a, |_| Ok(true)).unwrap());
    assert!(!memo.get(&b, |_| Ok(false)).unwrap());
    assert!(!memo
        .get(&b, |_| panic!("recent entry should be cached"))
        .unwrap());
    assert_eq!(memo.entries.len(), 1);
    assert!(!memo.get(&a, |_| Ok(false)).unwrap());
}
