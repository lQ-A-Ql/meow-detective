use domain::structure::{
    revoke_case_revisions, revoke_source_generation, revoke_source_revision, RevisionReadLease,
};

#[test]
fn replacing_a_generation_then_a_source_never_revalidates_an_older_reader() {
    let revision = RevisionReadLease::acquire("first", "a");
    let generation = RevisionReadLease::acquire_generation("first", "a");
    let neighbor = RevisionReadLease::acquire("first", "b");
    let other = RevisionReadLease::acquire("second", "a");
    revoke_source_generation("first", "a");
    assert!(revision.is_current());
    assert!(!generation.is_current());
    let fresh = RevisionReadLease::acquire_generation("first", "a");
    assert!(fresh.is_current());
    revoke_source_revision("first", "a");
    assert!(!revision.is_current());
    assert!(!fresh.is_current());
    assert!(neighbor.is_current());
    let reopened = RevisionReadLease::acquire("first", "a");
    assert!(reopened.is_current());
    assert!(!generation.is_current());
    revoke_case_revisions("first");
    assert!(!reopened.is_current());
    assert!(!neighbor.is_current());
    assert!(other.is_current());
}
