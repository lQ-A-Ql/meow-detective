use super::*;

impl CapabilityIndex {
    pub(crate) fn new(limit: usize) -> Result<Self, FrontierError> {
        Self::with_limits(limit, limit)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[test]
fn recovered_metadata_is_published_once_with_its_original_capability_at_capacity() {
    use domain::structure::{
        ByteCoverage, ByteRange, CapabilityIntegrity, CapabilityKind, CapabilityRef, TargetCoverage,
    };

    let range = ByteRange::new(0, 8).unwrap();
    let original = CapabilityEntry {
        capability: CapabilityRef::new(
            "recovered-member".into(),
            "recovered-view".into(),
            CapabilityKind::BlockRange,
            1,
            CapabilityIntegrity::NativeVerified {
                verifier_id: "native-reader".into(),
                witness_sha256: "a".repeat(64),
            },
            TargetCoverage::Bytes(ByteCoverage {
                target_size: 8,
                requested: vec![range],
                verified: vec![range],
                native_holes: vec![],
                unknown: vec![],
                unreadable: vec![],
            }),
        )
        .unwrap(),
        scope_id: "collection".into(),
        native_roles: BTreeSet::from(["data".into()]),
    };
    let id = original.capability.id.clone();
    let mut index = CapabilityIndex::with_limits(1, 1).unwrap();
    let mut frontier = Frontier::new(1).unwrap();
    index
        .restore_metadata(std::slice::from_ref(&original), &mut frontier)
        .unwrap();
    assert!(frontier.is_empty());
    assert_eq!(
        index
            .prepare_batch(std::slice::from_ref(&original), &mut frontier)
            .unwrap()
            .publish(),
        vec![id.clone()]
    );
    assert_eq!(frontier.pop(), Some(id));
    assert!(index
        .prepare_batch(std::slice::from_ref(&original), &mut frontier)
        .unwrap()
        .publish()
        .is_empty());
    assert!(frontier.is_empty());
    assert_eq!(index.len(), 1);
}
