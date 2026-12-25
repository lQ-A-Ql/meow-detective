use super::*;
use crate::lineage_archive::index_key;

#[test]
fn a_verified_history_filter_only_excludes_absent_keys() {
    let mut keys = HistoryKeys::new();
    keys.remember(Index::Head, "prior-head");
    keys.remember(Index::Version, "prior-version");
    assert!(!keys.excludes(Index::Head, "prior-head"));
    assert!(!keys.excludes(Index::Version, "prior-version"));
    assert!(keys.excludes(Index::Head, "prior-version"));
    assert!(keys.excludes(Index::Head, "new-head"));
    // A hash collision can only send an absent key through exact lookup.
    keys.remember(Index::Head, "new-head");
    assert!(!keys.excludes(Index::Head, "new-head"));
}

#[test]
fn history_keeps_a_fixed_budget_past_the_old_limit() {
    let mut keys = HistoryKeys::new();
    for i in 0..300_000 {
        keys.remember(Index::Head, &format!("head-{i}"));
    }
    assert_eq!(
        keys.entries.len() * 8,
        ArchiveHistory::FILTER_BYTES as usize
    );
    for i in 0..300_000 {
        assert!(!keys.excludes(Index::Head, &format!("head-{i}")));
    }
}

#[test]
fn history_index_key_must_match_scope_family_and_ordinal() {
    let name = family(Index::Head);
    let key = index_key("archive", Index::Head, "head", Some(2)).unwrap();
    assert_eq!(
        history_id(name, "archive", 2, &key, &2u64.to_be_bytes()).unwrap(),
        "head"
    );
    assert!(history_id(name, "different", 2, &key, &2u64.to_be_bytes()).is_err());
    assert!(history_id(name, "archive", 1, &key, &2u64.to_be_bytes()).is_err());
    assert!(history_id(name, "archive", 2, &key, &1u64.to_be_bytes()).is_err());
    assert!(history_id(
        family(Index::Version),
        "archive",
        2,
        &key,
        &2u64.to_be_bytes()
    )
    .is_err());
}
