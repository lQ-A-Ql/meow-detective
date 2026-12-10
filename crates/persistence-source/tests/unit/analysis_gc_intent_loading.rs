use super::*;
use crate::publication::analysis_gc::{
    retired,
    tests::{fixture, old_generation},
};
use std::collections::HashSet;

#[test]
fn a_scanned_intent_completed_before_loading_has_no_remaining_owner_or_record() {
    let (_root, directory, source) = fixture();
    let old = old_generation(&source);
    let guard = crate::control::connections::try_begin_generation_gc(&directory)
        .unwrap()
        .unwrap();
    let pending = retired::stage(
        &guard,
        &directory,
        source.database().path(),
        &old,
        &DataSourceId("source".into()),
        &HashSet::new(),
    )
    .unwrap()
    .unwrap();
    let entry = std::fs::read_dir(&directory)
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| entry.path() == pending.path)
        .unwrap();
    let removal = retired::prepare_removal(
        &guard,
        &directory,
        source.database().path(),
        pending,
        &HashSet::new(),
    )
    .unwrap()
    .unwrap();
    drop(guard);
    removal.remove().unwrap();
    assert!(matches!(
        load(&entry.path(), &DataSourceId("source".into())).unwrap(),
        LoadedIntent::Absent
    ));
    assert!(!entry.path().exists());
    assert!(source.database().path().is_dir());
}
