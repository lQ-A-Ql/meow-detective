use domain::structure::{AcquisitionId, SourceBinding, SourceCaptureRef, SourceRevisionRef};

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
            .dependencies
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

    assert!(error.to_string().contains("dependencies"));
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

    assert!(error.to_string().contains("dependencies"));
}
