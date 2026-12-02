use domain::structure::{
    canonical_identity, canonical_identity_digest, AcquisitionId, ActivitySubject, ByteCoverage,
    ByteRange, SourceCaptureRef, SourceRevisionRef, TargetCoverage, TargetSelector,
};

fn capture() -> SourceCaptureRef {
    SourceCaptureRef::new(
        SourceRevisionRef {
            case_id: "case".into(),
            source_id: "source".into(),
            revision: 1,
        },
        AcquisitionId::new("acquisition").unwrap(),
    )
    .unwrap()
}

fn target() -> TargetSelector {
    TargetSelector::Block {
        view_id: "registered-view".into(),
        range: ByteRange::new(0, 4).unwrap(),
    }
}

fn coverage() -> TargetCoverage {
    TargetCoverage::Bytes(ByteCoverage {
        target_size: 4,
        requested: vec![ByteRange::new(0, 4).unwrap()],
        verified: vec![],
        unknown: vec![ByteRange::new(0, 4).unwrap()],
        unreadable: vec![],
        native_holes: vec![],
    })
}

#[test]
fn target_subject_preserves_existing_selector_identity_and_digest() {
    let selector = target();
    let subject = ActivitySubject::Target {
        selector: selector.clone(),
    };
    assert_eq!(subject.target(), Some(&selector));
    assert_eq!(subject.source(), None);
    assert_eq!(subject.identity().unwrap(), selector.identity().unwrap());
    assert_eq!(
        subject.selector_digest().unwrap(),
        canonical_identity_digest("target-selector-v1", &selector).unwrap()
    );
    let json = serde_json::to_value(&subject).unwrap();
    assert_eq!(json["kind"], "target");
    assert_eq!(json["selector"], serde_json::to_value(selector).unwrap());
    assert_eq!(
        serde_json::from_value::<ActivitySubject>(json).unwrap(),
        subject
    );
}

#[test]
fn source_subject_binds_the_exact_capture_and_has_no_target_selector() {
    let capture = capture();
    let subject = ActivitySubject::Source {
        capture: capture.clone(),
    };
    assert_eq!(subject.source(), Some(&capture));
    assert_eq!(subject.target(), None);
    assert_eq!(
        subject.identity().unwrap(),
        canonical_identity("source-capture-v1", &capture).unwrap()
    );
    assert_eq!(
        subject.selector_digest().unwrap(),
        canonical_identity_digest("source-capture-v1", &capture).unwrap()
    );
    let json = serde_json::to_value(&subject).unwrap();
    assert_eq!(json["kind"], "source");
    assert!(json.get("selector").is_none());
    assert_eq!(
        serde_json::from_value::<ActivitySubject>(json).unwrap(),
        subject
    );
    let mut other = capture;
    other.source.revision += 1;
    assert_ne!(
        subject.identity().unwrap(),
        ActivitySubject::Source { capture: other }
            .identity()
            .unwrap()
    );
}

#[test]
fn coverage_is_required_for_targets_and_absent_for_sources() {
    let source = ActivitySubject::Source { capture: capture() };
    let target = ActivitySubject::Target { selector: target() };
    let coverage = coverage();
    source.validate_coverage(None).unwrap();
    target.validate_coverage(Some(&coverage)).unwrap();
    assert!(source.validate_coverage(Some(&coverage)).is_err());
    assert!(target.validate_coverage(None).is_err());
    let TargetCoverage::Bytes(mut proven) = coverage else {
        unreachable!()
    };
    proven.verified = std::mem::take(&mut proven.unknown);
    assert!(target
        .validate_coverage(Some(&TargetCoverage::Bytes(proven)))
        .is_err());
}

#[test]
fn subject_schema_rejects_missing_kind_foreign_fields_and_zero_revision() {
    let original = serde_json::to_value(ActivitySubject::Source { capture: capture() }).unwrap();
    let mut missing = original.clone();
    missing.as_object_mut().unwrap().remove("kind");
    assert!(serde_json::from_value::<ActivitySubject>(missing).is_err());
    let mut extra = original.clone();
    extra["selector"] = serde_json::to_value(target()).unwrap();
    assert!(serde_json::from_value::<ActivitySubject>(extra).is_err());
    let mut invalid = original;
    invalid["capture"]["source"]["revision"] = 0.into();
    assert!(serde_json::from_value::<ActivitySubject>(invalid).is_err());
}
