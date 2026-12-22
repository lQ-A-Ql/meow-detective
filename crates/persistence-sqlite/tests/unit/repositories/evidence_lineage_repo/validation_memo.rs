use super::super::Requirement;
use super::*;

#[test]
fn receipt_prefixes_do_not_revalidate_older_inputs_after_capacity_eviction() {
    let mut memo = ReceiptInputMemo::new(4);
    memo.remember("prefix-0".into());
    for segment in 1..=24 {
        assert!(memo.contains(&format!("prefix-{}", segment - 1)));
        memo.remember(format!("segment-{segment}"));
        memo.remember(format!("prefix-{segment}"));
    }
    assert!(!memo.contains("prefix-0"));
    assert!(memo.contains("prefix-24"));
    assert_eq!(memo.completed.len(), 4);
    assert_eq!(memo.take_capacity_evictions(), 45);
    assert_eq!(memo.take_capacity_evictions(), 0);
    memo.clear();
    assert!(!memo.contains("prefix-24"));
    memo.remember("prefix-24".into());
    assert_eq!(memo.order.len(), 1);
}

fn key(id: &str) -> ValidationKey {
    ValidationKey::Reference(Requirement::Available, id.into())
}

fn remember(memo: &mut ValidationMemo, id: &str, dependencies: &[&str]) {
    let reference = key(id);
    let ordinal = memo.track(
        reference.clone(),
        dependencies.iter().map(|id| key(id)).collect(),
    );
    memo.complete(&reference, ordinal);
}

#[test]
fn changed_subject_invalidates_every_transitive_consumer_and_preserves_unrelated_proofs() {
    let mut memo = ValidationMemo::new(32, 64);
    remember(&mut memo, "file", &[]);
    remember(&mut memo, "first", &["file"]);
    remember(&mut memo, "second", &["first"]);
    remember(&mut memo, "independent", &[]);
    memo.invalidate(&key("file"));
    for id in ["file", "first", "second"] {
        assert!(!memo.contains(&key(id)));
    }
    assert!(memo.contains(&key("independent")));
    assert_eq!(memo.entries.len(), 1);
    assert_eq!(memo.take_capacity_evictions(), 0);
    assert_eq!(memo.relations, 0);
}

#[test]
fn entry_eviction_removes_consumers_before_their_dependency_tracking_is_released() {
    let mut memo = ValidationMemo::new(3, 8);
    remember(&mut memo, "file", &[]);
    remember(&mut memo, "first", &["file"]);
    remember(&mut memo, "second", &["first"]);
    remember(&mut memo, "new", &[]);
    assert!(!memo.contains(&key("first")));
    assert!(!memo.contains(&key("second")));
    assert!(memo.contains(&key("new")));
    assert!(memo.entries.len() <= 3);
    assert_eq!(memo.take_capacity_evictions(), 1);
    assert_eq!(memo.take_capacity_evictions(), 0);
    assert_eq!(memo.relations, 0);
}

#[test]
fn relationship_capacity_never_accepts_an_incompletely_tracked_proof() {
    let mut memo = ValidationMemo::new(10, 2);
    remember(&mut memo, "root", &["one", "two", "three"]);
    assert!(!memo.contains(&key("root")));
    assert!(memo.entries.is_empty());
    remember(&mut memo, "root", &["one", "two"]);
    assert!(memo.contains(&key("root")));
    remember(&mut memo, "consumer", &["root"]);
    assert!(!memo.contains(&key("root")));
    assert!(memo.relations <= 2);
    memo.invalidate(&key("root"));
    assert!(!memo.contains(&key("consumer")));
}

#[test]
fn old_completion_cannot_confirm_a_recreated_placeholder() {
    let mut memo = ValidationMemo::new(3, 8);
    let original = memo.track(key("root"), BTreeSet::from([key("leaf")]));
    memo.invalidate(&key("root"));
    remember(&mut memo, "consumer", &["root"]);
    memo.complete(&key("root"), original);
    assert!(!memo.contains(&key("root")));
    memo.invalidate(&key("root"));
    assert!(!memo.contains(&key("consumer")));
}

#[test]
fn cyclic_availability_dependencies_are_invalidated_together() {
    let mut memo = ValidationMemo::new(8, 8);
    remember(&mut memo, "file", &["assertion"]);
    remember(&mut memo, "assertion", &["file"]);
    remember(&mut memo, "consumer", &["assertion"]);
    memo.invalidate(&key("file"));
    assert!(memo.entries.is_empty());
    assert!(memo.order.is_empty());
    assert_eq!(memo.relations, 0);
}

#[test]
fn independent_subject_insertions_retain_all_other_completed_results_within_the_budget() {
    let mut memo = ValidationMemo::new(4096, 16384);
    for index in 0..1000 {
        remember(&mut memo, &format!("subject-{index}"), &[]);
    }
    memo.invalidate(&key("subject-500"));
    for index in 0..1000 {
        assert_eq!(
            memo.contains(&key(&format!("subject-{index}"))),
            index != 500
        );
    }
    assert_eq!(memo.entries.len(), 999);
    memo.clear();
    assert!(memo.entries.is_empty());
    assert!(memo.order.is_empty());
}
