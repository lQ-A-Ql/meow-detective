use prost::Message;
use transport::proto::meow::common::v1::{SourceCaptureRef, SourceRevisionRef};
use transport::proto::meow::evidence::v1::EvidenceBinding;

fn revision(source_id: &str, revision: u64) -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: "case-1".into(),
        source_id: source_id.into(),
        revision,
    }
}

fn binding() -> EvidenceBinding {
    EvidenceBinding {
        capture: Some(SourceCaptureRef {
            source: Some(revision("source-a", 7)),
            acquisition_id: "acq-1".into(),
        }),
        scope_fingerprint: vec![0xab; 32],
        generation_identity: "source.fjall.0007".into(),
        dependencies: vec![revision("source-a", 7), revision("source-b", 3)],
    }
}

#[test]
fn evidence_binding_round_trips_binary() {
    let value = binding();
    let encoded = value.encode_to_vec();
    let decoded = EvidenceBinding::decode(encoded.as_slice()).expect("decode binding");
    assert_eq!(decoded, value);
}

#[test]
fn evidence_binding_preserves_absent_capture() {
    let value = EvidenceBinding {
        capture: None,
        scope_fingerprint: Vec::new(),
        generation_identity: String::new(),
        dependencies: Vec::new(),
    };
    let encoded = value.encode_to_vec();
    let decoded = EvidenceBinding::decode(encoded.as_slice()).expect("decode binding");
    assert_eq!(decoded, value);
}

#[test]
fn evidence_binding_preserves_raw_fingerprint_bytes() {
    let value = binding();
    let decoded =
        EvidenceBinding::decode(value.encode_to_vec().as_slice()).expect("decode binding");
    assert_eq!(decoded.scope_fingerprint.len(), 32);
    assert_eq!(decoded.scope_fingerprint, vec![0xab; 32]);
}
