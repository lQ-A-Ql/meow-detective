use domain::structure::{
    AcquisitionId, DigestVerification, SourceCaptureRef, SourceRevisionContent, SourceRevisionRef,
    StructureBootstrapDefinition, StructureBootstrapError, StructureBootstrapObservationReceipt,
    StructureBootstrapResult, StructureBootstrapSourceKind, StructureIntakeRef, TargetFailure,
    STRUCTURE_BOOTSTRAP_SCHEMA,
};

fn definition() -> StructureBootstrapDefinition {
    StructureBootstrapDefinition {
        schema_version: STRUCTURE_BOOTSTRAP_SCHEMA,
        input: StructureIntakeRef {
            case_id: "case-bootstrap".into(),
            ticket_id: "ticket-bootstrap".into(),
            source_id: "source-bootstrap".into(),
            acquisition_id: AcquisitionId::new("acquisition-bootstrap").unwrap(),
        },
        request_sha256: "a".repeat(64),
        source_kind: StructureBootstrapSourceKind::RawFile,
    }
}

#[test]
fn definition_round_trip_has_no_registered_revision_or_content_claim() {
    let definition = definition();
    let json = serde_json::to_value(&definition).unwrap();
    for key in ["capture", "revision", "generation", "view", "receipt"] {
        assert!(json.get(key).is_none(), "{key}");
        assert!(json["input"].get(key).is_none(), "{key}");
    }
    assert_eq!(
        definition,
        serde_json::from_value::<StructureBootstrapDefinition>(json).unwrap()
    );
}

#[test]
fn definition_identity_binds_every_authorization_component_and_source_kind() {
    let definition = definition();
    let identity = definition.identity().unwrap();
    let mut changes = vec![definition.clone(); 7];
    changes[0].input.case_id.push_str("-changed");
    changes[1].input.ticket_id.push_str("-changed");
    changes[2].input.source_id.push_str("-changed");
    changes[3].input.acquisition_id = AcquisitionId::new("another-acquisition").unwrap();
    changes[4].request_sha256 = "b".repeat(64);
    changes[5].source_kind = StructureBootstrapSourceKind::E01File;
    changes[6].source_kind = StructureBootstrapSourceKind::LogicalDirectory;
    for changed in changes {
        assert_ne!(identity, changed.identity().unwrap());
    }
}

#[test]
fn definitions_reject_unknown_fields_schema_drift_and_invalid_digests() {
    let definition = definition();
    let mut json = serde_json::to_value(&definition).unwrap();
    json["capture"] = serde_json::json!({"revision": 0});
    assert!(serde_json::from_value::<StructureBootstrapDefinition>(json).is_err());
    let mut json = serde_json::to_value(&definition).unwrap();
    json["input"]["revision"] = serde_json::json!(1);
    assert!(serde_json::from_value::<StructureBootstrapDefinition>(json).is_err());
    let mut changed = definition.clone();
    changed.schema_version += 1;
    assert!(matches!(
        changed.validate(),
        Err(StructureBootstrapError::Schema)
    ));
    for digest in ["A".repeat(64), "0".repeat(63), "g".repeat(64)] {
        changed = definition.clone();
        changed.request_sha256 = digest;
        assert!(matches!(
            changed.validate(),
            Err(StructureBootstrapError::Digest)
        ));
        assert!(serde_json::from_str::<StructureBootstrapDefinition>(
            &serde_json::to_string(&changed).unwrap()
        )
        .is_err());
    }
}

#[test]
fn failed_bootstrap_preserves_typed_failure_without_success_fields() {
    let result = StructureBootstrapResult::Failed {
        definition: definition(),
        failure: TargetFailure::IoUnavailable,
    };
    result.validate().unwrap();
    assert_eq!(result.definition(), &definition());
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["state"], "failed");
    assert!(json.get("receipt").is_none());
    assert_eq!(
        result,
        serde_json::from_value::<StructureBootstrapResult>(json.clone()).unwrap()
    );
    let mut invalid = json;
    invalid["receipt"] = serde_json::json!({});
    assert!(serde_json::from_value::<StructureBootstrapResult>(invalid).is_err());
    assert!(result.capture().is_none());
    assert!(result.receipt_id().is_none());
    assert!(result.producer_owner_id().is_none());
    assert!(result.failure().is_some());
}

fn observation(kind: StructureBootstrapSourceKind) -> StructureBootstrapObservationReceipt {
    let mut definition = definition();
    definition.source_kind = kind;
    let capture = SourceCaptureRef::new(
        SourceRevisionRef {
            case_id: definition.input.case_id.clone(),
            source_id: definition.input.source_id.clone(),
            revision: 7,
        },
        definition.input.acquisition_id.clone(),
    )
    .unwrap();
    let metadata = match kind {
        StructureBootstrapSourceKind::LocalDisk => None,
        StructureBootstrapSourceKind::LogicalDirectory
        | StructureBootstrapSourceKind::LogicalArchive => {
            Some(format!("source-catalog:{}", "b".repeat(64)))
        }
        StructureBootstrapSourceKind::AndroidSparse => {
            Some(format!("metadata-blake3-v3:{}", "c".repeat(64)))
        }
        StructureBootstrapSourceKind::NestedRange => Some("d".repeat(64)),
        _ => panic!("unexpected observation kind"),
    };
    StructureBootstrapObservationReceipt::new(
        definition,
        capture.clone(),
        "native-owner".into(),
        SourceRevisionContent::observed(capture.acquisition_id, 4096, metadata),
    )
    .unwrap()
}

#[test]
fn native_observation_round_trip_preserves_authorization_owner_capture_and_digest_absence() {
    for kind in [
        StructureBootstrapSourceKind::LocalDisk,
        StructureBootstrapSourceKind::LogicalDirectory,
        StructureBootstrapSourceKind::LogicalArchive,
        StructureBootstrapSourceKind::AndroidSparse,
        StructureBootstrapSourceKind::NestedRange,
    ] {
        let receipt = observation(kind);
        let result = StructureBootstrapResult::Observed {
            receipt: Box::new(receipt.clone()),
        };
        result.validate().unwrap();
        assert_eq!(result.capture(), Some(&receipt.capture));
        assert_eq!(result.receipt_id(), Some(receipt.id.as_str()));
        assert_eq!(result.producer_owner_id(), Some("native-owner"));
        assert!(result.failure().is_none());
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["state"], "observed");
        assert!(json["receipt"].get("logical").is_none());
        assert!(json["receipt"].get("physical").is_none());
        assert!(json["receipt"]["content"]["logicalSha256"].is_null());
        assert!(json["receipt"]["content"]["containerSha256"].is_null());
        assert_eq!(
            result,
            serde_json::from_value::<StructureBootstrapResult>(json).unwrap()
        );
    }
}

#[test]
fn observation_rejects_byte_verification_claims_and_cross_authorization_capture() {
    let original = observation(StructureBootstrapSourceKind::AndroidSparse);
    let mut changed = original.clone();
    changed.content.logical_sha256 = Some("a".repeat(64));
    changed.content.logical_sha256_status = DigestVerification::Verified;
    assert!(changed.validate().is_err());
    let mut changed = original.clone();
    changed.content.container_sha256 = Some("a".repeat(64));
    changed.content.container_sha256_status = DigestVerification::Recorded;
    assert!(changed.validate().is_err());
    let mut changed = original.clone();
    changed.capture.acquisition_id = AcquisitionId::new("unrelated-acquisition").unwrap();
    assert!(changed.validate().is_err());
    let mut changed = original.clone();
    changed.definition.source_kind = StructureBootstrapSourceKind::RawFile;
    assert!(changed.validate().is_err());
    let mut json = serde_json::to_value(original).unwrap();
    json["physical"] = serde_json::json!({});
    assert!(serde_json::from_value::<StructureBootstrapObservationReceipt>(json).is_err());
}

#[test]
fn observation_identity_binds_exact_revision_metadata_producer_and_native_kind() {
    let original = observation(StructureBootstrapSourceKind::NestedRange);
    let mut changes = vec![original.clone(); 5];
    changes[0].capture.source.revision += 1;
    changes[1].owner_id = "another-producer".into();
    changes[2].content.logical_size += 1;
    changes[3].content.metadata_identity = Some("e".repeat(64));
    changes[4].definition.request_sha256 = "f".repeat(64);
    for changed in changes {
        assert_ne!(changed.canonical_id().unwrap(), original.id);
        assert!(
            serde_json::from_str::<StructureBootstrapObservationReceipt>(
                &serde_json::to_string(&changed).unwrap(),
            )
            .is_err()
        );
    }
}
