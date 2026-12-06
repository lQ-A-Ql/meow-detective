use domain::structure::{
    AcquisitionId, SourceBinding, SourceCaptureRef, SourceRevisionRef, ViewModelError,
};

fn revision(source_id: &str, revision: u64) -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: "case-1".into(),
        source_id: source_id.into(),
        revision,
    }
}

fn capture() -> SourceCaptureRef {
    SourceCaptureRef::new(revision("source-a", 7), AcquisitionId("acq-1".into())).unwrap()
}

fn fingerprint() -> String {
    "ab".repeat(32)
}

#[test]
fn binding_sorts_and_deduplicates_dependencies() {
    let binding = SourceBinding::new(
        capture(),
        fingerprint(),
        "source.fjall.0007",
        vec![
            revision("source-b", 3),
            revision("source-a", 7),
            revision("source-b", 3),
        ],
    )
    .unwrap();

    assert_eq!(
        binding
            .dependencies()
            .iter()
            .map(|item| item.source_id.as_str())
            .collect::<Vec<_>>(),
        vec!["source-a", "source-b"]
    );
}

#[test]
fn binding_rejects_missing_own_revision() {
    let error = SourceBinding::new(
        capture(),
        fingerprint(),
        "source.fjall.0007",
        vec![revision("source-b", 3)],
    )
    .unwrap_err();

    assert!(matches!(
        error,
        ViewModelError::EmptyField {
            field: "dependencies"
        }
    ));
}

#[test]
fn binding_rejects_uppercase_fingerprint() {
    let error = SourceBinding::new(
        capture(),
        "AB".repeat(32),
        "source.fjall.0007",
        vec![revision("source-a", 7)],
    )
    .unwrap_err();

    assert!(error.to_string().contains("scope_fingerprint"));
}

#[test]
fn binding_rejects_empty_generation() {
    let error = SourceBinding::new(capture(), fingerprint(), "", vec![revision("source-a", 7)])
        .unwrap_err();

    assert!(error.to_string().contains("generation_identity"));
}

#[test]
fn binding_rejects_duplicate_source_after_sorting() {
    let error = SourceBinding::new(
        capture(),
        fingerprint(),
        "source.fjall.0007",
        vec![revision("source-a", 7), revision("source-a", 8)],
    )
    .unwrap_err();

    assert!(matches!(error, ViewModelError::NonCanonicalParents));
}

#[test]
fn binding_rejects_invalid_dependency_identity() {
    for dependency in [revision("", 3), revision("   ", 3), revision("source-b", 0)] {
        assert!(SourceBinding::new(
            capture(),
            fingerprint(),
            "source.fjall.0007",
            vec![revision("source-a", 7), dependency],
        )
        .is_err());
    }
}

#[test]
fn binding_rejects_cross_case_dependency() {
    let mut foreign = revision("source-b", 3);
    foreign.case_id = "case-2".into();
    assert!(matches!(
        SourceBinding::new(
            capture(),
            fingerprint(),
            "source.fjall.0007",
            vec![revision("source-a", 7), foreign],
        ),
        Err(ViewModelError::CrossCaseParents)
    ));
}

#[test]
fn canonical_binding_rejects_unsorted_or_duplicate_dependencies() {
    for dependencies in [
        vec![revision("source-b", 3), revision("source-a", 7)],
        vec![revision("source-a", 7), revision("source-a", 7)],
    ] {
        assert!(matches!(
            SourceBinding::from_canonical(
                capture(),
                fingerprint(),
                "source.fjall.0007",
                dependencies,
            ),
            Err(ViewModelError::NonCanonicalParents)
        ));
    }
}

fn serialized_binding() -> serde_json::Value {
    serde_json::to_value(
        SourceBinding::new(
            capture(),
            fingerprint(),
            "source.fjall.0007",
            vec![revision("source-a", 7), revision("source-b", 3)],
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn binding_deserialization_preserves_verified_identity() {
    let json = serialized_binding();
    let restored: SourceBinding = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(restored).unwrap(), json);
}

#[test]
fn binding_deserialization_rejects_invalid_fingerprint() {
    for fingerprint in [String::new(), "0".into(), "AB".repeat(32)] {
        let mut json = serialized_binding();
        json["scopeFingerprint"] = fingerprint.into();
        assert!(serde_json::from_value::<SourceBinding>(json).is_err());
    }
}

#[test]
fn binding_deserialization_rejects_noncanonical_dependency_order() {
    let mut json = serialized_binding();
    json["dependencies"].as_array_mut().unwrap().reverse();
    assert!(serde_json::from_value::<SourceBinding>(json).is_err());
}

#[test]
fn binding_deserialization_rejects_invalid_dependency_revision() {
    let mut json = serialized_binding();
    json["dependencies"][1]["revision"] = 0.into();
    assert!(serde_json::from_value::<SourceBinding>(json).is_err());
}

#[test]
fn binding_deserialization_rejects_unknown_fields() {
    let mut json = serialized_binding();
    json["unexpected"] = true.into();
    assert!(serde_json::from_value::<SourceBinding>(json).is_err());
}
