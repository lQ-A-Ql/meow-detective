use super::*;
use crate::tests::catalog_fixture;
use domain::structure::canonical_identity;

#[test]
fn automatic_retry_selection_includes_derived_consumers_and_preserves_unrelated_sources() {
    let mut fixture = catalog_fixture::Fixture::new();
    let parent = fixture.input("parent");
    let derived = fixture.input("derived");
    let unrelated = fixture.input("unrelated");
    let request = fixture.request(vec![parent.capture.clone(), unrelated.capture.clone()]);
    let mut consumers = TargetConsumers::new(&request).unwrap();
    consumers
        .bind_derived(&parent.capture, &derived.capture)
        .unwrap();
    let parent_id = canonical_identity("source-capture-v1", &parent.capture).unwrap();
    let derived_id = canonical_identity("source-capture-v1", &derived.capture).unwrap();
    let unrelated_id = canonical_identity("source-capture-v1", &unrelated.capture).unwrap();
    let selected = consumers
        .resolve(Some(&RunControlScope::Targets {
            target_ids: BTreeSet::from([parent_id.clone()]),
        }))
        .unwrap();
    assert_eq!(selected, BTreeSet::from([parent_id, derived_id]));
    assert!(!selected.contains(&unrelated_id));
}
