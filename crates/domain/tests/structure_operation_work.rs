use std::collections::BTreeSet;

use domain::structure::{OrderingRequirement, WorkIdentity};

fn work() -> WorkIdentity {
    WorkIdentity {
        operation_id: "inspect".into(),
        adapter_id: "adapter".into(),
        adapter_version: "1".into(),
        goal_id: "goal".into(),
        input_capability_versions: BTreeSet::from(["a".into(), "b".into()]),
        selector_sha256: "a".repeat(64),
        version_witness_sha256: "b".repeat(64),
        scope_witness_sha256: "c".repeat(64),
        ordering: OrderingRequirement::Unordered,
        policy_version: "1".into(),
    }
}

#[test]
fn work_identity_normalizes_input_sets_and_preserves_ordering() {
    let original = work();
    let mut reordered = original.clone();
    reordered.input_capability_versions =
        ["b".into(), "a".into(), "a".into()].into_iter().collect();
    assert_eq!(original.key().unwrap(), reordered.key().unwrap());
    reordered.ordering = OrderingRequirement::NativeSequence {
        domain: "journal".into(),
        boundary_sha256: "d".repeat(64),
    };
    assert_ne!(original.key().unwrap(), reordered.key().unwrap());
    assert_eq!(
        serde_json::from_str::<WorkIdentity>(&serde_json::to_string(&original).unwrap()).unwrap(),
        original
    );
}

#[test]
fn work_deserialization_rejects_unknown_and_required_missing_fields() {
    let mut serialized = serde_json::to_value(work()).unwrap();
    serialized["unknownField"] = serde_json::json!(true);
    assert!(serde_json::from_value::<WorkIdentity>(serialized).is_err());
    for field in [
        "operationId",
        "adapterId",
        "adapterVersion",
        "goalId",
        "inputCapabilityVersions",
        "selectorSha256",
        "versionWitnessSha256",
        "scopeWitnessSha256",
        "ordering",
        "policyVersion",
    ] {
        let mut serialized = serde_json::to_value(work()).unwrap();
        serialized.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<WorkIdentity>(serialized).is_err());
    }
}

#[test]
fn work_deserialization_actively_rejects_empty_identity_fields_and_input_sets() {
    let original = work();
    original.validate().unwrap();
    for field in [
        "operationId",
        "adapterId",
        "adapterVersion",
        "goalId",
        "policyVersion",
    ] {
        for invalid in ["", " "] {
            let mut serialized = serde_json::to_value(&original).unwrap();
            serialized[field] = serde_json::json!(invalid);
            assert!(serde_json::from_value::<WorkIdentity>(serialized).is_err());
        }
    }
    for references in [
        serde_json::json!([]),
        serde_json::json!(["a", ""]),
        serde_json::json!(["a", " "]),
    ] {
        let mut serialized = serde_json::to_value(&original).unwrap();
        serialized["inputCapabilityVersions"] = references;
        assert!(serde_json::from_value::<WorkIdentity>(serialized).is_err());
    }
}

#[test]
fn work_deserialization_actively_rejects_invalid_digests_and_ordering() {
    for field in [
        "selectorSha256",
        "versionWitnessSha256",
        "scopeWitnessSha256",
    ] {
        let mut serialized = serde_json::to_value(work()).unwrap();
        serialized[field] = serde_json::json!("A".repeat(64));
        assert!(serde_json::from_value::<WorkIdentity>(serialized).is_err());
    }
    for ordering in [
        serde_json::json!({"kind": "unordered", "domain": "unexpected"}),
        serde_json::json!({"kind": "native_sequence", "domain": "", "boundarySha256": "a".repeat(64)}),
        serde_json::json!({"kind": "native_sequence", "domain": "journal", "boundarySha256": ""}),
        serde_json::json!({"kind": "namespace_key", "snapshot": "", "descending": false}),
        serde_json::json!({"kind": "namespace_key", "snapshot": "fixed"}),
    ] {
        let mut serialized = serde_json::to_value(work()).unwrap();
        serialized["ordering"] = ordering;
        assert!(serde_json::from_value::<WorkIdentity>(serialized).is_err());
    }
}

#[test]
fn every_work_ordering_round_trips_and_changes_work_identity() {
    let mut identities = BTreeSet::new();
    for ordering in [
        OrderingRequirement::Unordered,
        OrderingRequirement::NativeSequence {
            domain: "journal".into(),
            boundary_sha256: "d".repeat(64),
        },
        OrderingRequirement::NamespaceKey {
            snapshot: "fixed".into(),
            descending: false,
        },
        OrderingRequirement::NamespaceKey {
            snapshot: "fixed".into(),
            descending: true,
        },
    ] {
        let work = WorkIdentity { ordering, ..work() };
        work.validate().unwrap();
        assert!(identities.insert(work.key().unwrap()));
        assert_eq!(
            serde_json::from_str::<WorkIdentity>(&serde_json::to_string(&work).unwrap()).unwrap(),
            work
        );
    }
}
