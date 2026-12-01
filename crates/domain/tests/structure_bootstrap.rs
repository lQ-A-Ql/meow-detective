use domain::structure::{
    AcquisitionId, StructureBootstrapDefinition, StructureBootstrapError, StructureBootstrapResult,
    StructureBootstrapSourceKind, StructureIntakeRef, TargetFailure, STRUCTURE_BOOTSTRAP_SCHEMA,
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
}
