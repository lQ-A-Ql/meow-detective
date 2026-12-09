use domain::structure::{AcquisitionId, SourceBinding, SourceCaptureRef, SourceRevisionRef};
use domain::{
    error::{ErrorCategory, ServiceErrorCategory},
    structure::ViewModelError,
};
use prost::Message;
use transport::binding::{from_proto, to_proto, BindingDecodeError, BindingEncodeError};
use transport::proto::meow::{common::v1 as common, evidence::v1 as evidence};

fn revision(source_id: &str, revision: u64) -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: "case-1".into(),
        source_id: source_id.into(),
        revision,
    }
}

fn binding() -> SourceBinding {
    let source = revision("source-a", u64::MAX);
    SourceBinding::new(
        SourceCaptureRef::new(source.clone(), AcquisitionId("acquisition-1".into())).unwrap(),
        "ab".repeat(32),
        "generation-1",
        vec![source, revision("source-b", 3)],
    )
    .unwrap()
}

fn proto_binding() -> evidence::EvidenceBinding {
    to_proto(&binding()).unwrap()
}

#[test]
fn conversion_preserves_all_revision_bits_and_raw_digest() {
    let expected = binding();
    let wire = to_proto(&expected).unwrap();
    let wire = evidence::EvidenceBinding::decode(wire.encode_to_vec().as_slice()).unwrap();
    assert_eq!(wire.scope_fingerprint, vec![0xab; 32]);
    assert_eq!(
        wire.capture
            .as_ref()
            .unwrap()
            .source
            .as_ref()
            .unwrap()
            .revision,
        u64::MAX
    );
    assert_eq!(from_proto(&wire).unwrap(), expected);
}

#[test]
fn conversion_rejects_absent_capture_or_source() {
    let mut wire = proto_binding();
    wire.capture = None;
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::MissingCapture)
    ));
    wire.capture = Some(common::SourceCaptureRef {
        source: None,
        acquisition_id: "acquisition-1".into(),
    });
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::MissingSource)
    ));
}

#[test]
fn conversion_rejects_invalid_capture_identity() {
    let mut wire = proto_binding();
    wire.capture.as_mut().unwrap().acquisition_id.clear();
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::Identity(_))
    ));
    let mut wire = proto_binding();
    wire.capture
        .as_mut()
        .unwrap()
        .source
        .as_mut()
        .unwrap()
        .revision = 0;
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::Identity(_))
    ));
}

#[test]
fn conversion_rejects_invalid_fingerprint_length() {
    for length in [0, 31, 33] {
        let mut wire = proto_binding();
        wire.scope_fingerprint.resize(length, 0xab);
        assert!(matches!(
            from_proto(&wire),
            Err(BindingDecodeError::Identity(_))
        ));
    }
}

#[test]
fn conversion_rejects_invalid_dependency_identity() {
    for (source_id, revision) in [("", 3), ("   ", 3), ("source-b", 0)] {
        let mut wire = proto_binding();
        wire.dependencies[1].source_id = source_id.into();
        wire.dependencies[1].revision = revision;
        assert!(matches!(
            from_proto(&wire),
            Err(BindingDecodeError::Identity(_))
        ));
    }
}

#[test]
fn conversion_rejects_noncanonical_dependencies() {
    let mut wire = proto_binding();
    wire.dependencies.reverse();
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::Identity(_))
    ));
    let mut wire = proto_binding();
    wire.dependencies.push(wire.dependencies[1].clone());
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::Identity(_))
    ));
}

#[test]
fn conversion_rejects_cross_case_and_missing_input_dependencies() {
    let mut wire = proto_binding();
    wire.dependencies[1].case_id = "case-2".into();
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::Identity(_))
    ));
    let mut wire = proto_binding();
    wire.dependencies.remove(0);
    assert!(matches!(
        from_proto(&wire),
        Err(BindingDecodeError::Identity(_))
    ));
}

#[test]
fn conversion_errors_use_the_direction_category() {
    assert_eq!(
        BindingDecodeError::MissingCapture.category(),
        ErrorCategory::Validation
    );
    let fingerprint = hex::decode("zz").unwrap_err();
    assert_eq!(
        BindingEncodeError::Fingerprint(fingerprint).category(),
        ErrorCategory::Internal
    );
    let identity = BindingEncodeError::Identity(ViewModelError::EmptyField { field: "test" });
    assert_eq!(identity.category(), ErrorCategory::Internal);
}
