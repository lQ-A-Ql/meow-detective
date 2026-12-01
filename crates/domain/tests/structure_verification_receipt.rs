use domain::structure::{
    canonical_identity_digest, ByteRangeSet, ReadVerification, SourceRevisionRef,
    StructureAttemptRef, VerificationReceipt, VerificationReceiptIdentity,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn receipt() -> VerificationReceipt {
    let bytes = b"verification receipt storage";
    let source = SourceRevisionRef {
        case_id: "case-a".into(),
        source_id: "source-a".into(),
        revision: 1,
    };
    let scope = canonical_identity_digest("source-read-scope-v1", &source).unwrap();
    let ranges = ByteRangeSet::full(bytes.len() as u64).unwrap();
    let attempt = StructureAttemptRef {
        attempt_id: "attempt-a".into(),
        owner: "owner-a".into(),
    };
    let identity = VerificationReceiptIdentity {
        scope: &scope,
        generation: "verified-physical-revision:1",
        target: "target-a",
        ranges: &ranges,
        adapter: "registered-source/1",
        policy: "registered-read/1",
        verification: ReadVerification::ContentDigest,
        expected: None,
        attempt: &attempt,
    };
    let id = identity.id().unwrap();
    let oracle = json!({
        "scope": scope, "generation": identity.generation, "target": identity.target,
        "ranges": ranges, "adapter": identity.adapter, "policy": identity.policy,
        "verification": identity.verification, "expected": null, "attempt": attempt,
    });
    assert_eq!(
        id,
        canonical_identity_digest("registered-verification-receipt-v1", &oracle).unwrap()
    );
    VerificationReceipt {
        id,
        source_revision: source.clone(),
        dependency_revisions: vec![source],
        scope_fingerprint: scope,
        generation_identity: "verified-physical-revision:1".into(),
        target_fingerprint: "target-a".into(),
        adapter_version: "registered-source/1".into(),
        policy_version: "registered-read/1".into(),
        ranges,
        bytes_verified: bytes.len() as u64,
        output_sha256: hex::encode(Sha256::digest(bytes)),
        expected_sha256: None,
        verification: ReadVerification::ContentDigest,
        attempt,
    }
}

#[test]
fn typed_identity_preserves_the_production_key_and_complete_body_round_trip() {
    let receipt = receipt();
    receipt.validate().unwrap();
    assert_eq!(receipt.id.len(), 64);
    let json = serde_json::to_string(&receipt).unwrap();
    assert_eq!(
        serde_json::from_str::<VerificationReceipt>(&json).unwrap(),
        receipt
    );
    let mut changed = receipt.clone();
    changed.output_sha256 = hex::encode(Sha256::digest(b"different verified output"));
    assert_eq!(changed.canonical_id().unwrap(), receipt.id);
    changed.validate().unwrap();
}

#[test]
fn identity_mutations_cannot_retain_another_attempts_receipt_id() {
    let original = receipt();
    for field in [
        "scopeFingerprint",
        "generationIdentity",
        "targetFingerprint",
        "adapterVersion",
        "policyVersion",
        "/attempt/attemptId",
        "/attempt/owner",
    ] {
        let mut wire = serde_json::to_value(&original).unwrap();
        if field.starts_with('/') {
            *wire.pointer_mut(field).unwrap() = json!("other-owner-window");
        } else {
            wire[field] = json!("changed");
        }
        assert!(serde_json::from_value::<VerificationReceipt>(wire).is_err());
    }
}

#[test]
fn coverage_digest_and_dependency_counterexamples_fail_before_storage() {
    let original = receipt();
    for (field, value) in [
        ("id", json!("invalid")),
        ("bytesVerified", json!(original.bytes_verified - 1)),
        ("outputSha256", json!("G".repeat(64))),
        (
            "expectedSha256",
            json!(hex::encode(Sha256::digest(b"other content"))),
        ),
        ("dependencyRevisions", json!([])),
        (
            "dependencyRevisions",
            json!([original.source_revision, original.source_revision]),
        ),
        (
            "dependencyRevisions",
            json!([{"caseId":"other","sourceId":"source-a","revision":1}]),
        ),
    ] {
        let mut wire = serde_json::to_value(&original).unwrap();
        wire[field] = value;
        assert!(serde_json::from_value::<VerificationReceipt>(wire).is_err());
    }
}

#[test]
fn exact_u64_fields_are_preserved_by_the_model_without_a_physical_read_claim() {
    let mut receipt = receipt();
    receipt.source_revision.revision = u64::MAX;
    receipt.dependency_revisions = vec![receipt.source_revision.clone()];
    receipt.ranges = ByteRangeSet::full(u64::MAX).unwrap();
    receipt.bytes_verified = u64::MAX;
    receipt.id = receipt.canonical_id().unwrap();
    let json = serde_json::to_string(&receipt).unwrap();
    assert!(json.contains("18446744073709551615"));
    assert_eq!(
        serde_json::from_str::<VerificationReceipt>(&json).unwrap(),
        receipt
    );
}

#[test]
fn receipt_and_attempt_unknown_fields_are_rejected() {
    for pointer in ["", "/attempt", "/sourceRevision", "/dependencyRevisions/0"] {
        let mut wire = serde_json::to_value(receipt()).unwrap();
        wire.pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("unexpected".into(), Value::Bool(true));
        assert!(serde_json::from_value::<VerificationReceipt>(wire).is_err());
    }
}
