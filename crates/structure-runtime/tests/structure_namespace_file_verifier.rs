#[path = "support/core_runtime_fixture.rs"]
mod fixture;

use domain::structure::StructureAttemptRef;
use evidence_access::structure_access::{
    RegisteredFileSession, RegisteredFileSessionError, TargetAccessError,
};
use std::sync::atomic::AtomicBool;
use structure_runtime::structure_runtime::namespace_file_verifier::{
    NamespaceFileVerificationError, NamespaceFileVerifier,
};

use fixture::Fixture;

fn attempt() -> StructureAttemptRef {
    StructureAttemptRef {
        attempt_id: "namespace-page-1".into(),
        owner: "namespace-verifier-test".into(),
    }
}

#[test]
fn ordinary_raw_sources_are_rejected_without_opening_a_file_reader() {
    let fixture = Fixture::new();
    let capture = fixture.source("raw-input", b"actual registered raw source");
    fixture.request(vec![capture.clone()]).validate().unwrap();
    let error = NamespaceFileVerifier::new(
        &fixture.connection,
        fixture.root.path(),
        capture.source,
        attempt(),
        &fixture.request(vec![]).resource_policy,
        &AtomicBool::new(false),
    )
    .err()
    .expect("RAW must be rejected by the namespace file adapter");
    assert!(matches!(
        error,
        NamespaceFileVerificationError::UnsupportedSource
    ));
}

#[test]
fn empty_attempt_and_unregistered_source_revision_are_rejected() {
    let fixture = Fixture::new();
    let capture = fixture.source("raw-input", b"actual registered raw source");
    let invalid_attempt = StructureAttemptRef {
        attempt_id: " \t".into(),
        ..attempt()
    };
    assert!(matches!(
        NamespaceFileVerifier::new(
            &fixture.connection,
            fixture.root.path(),
            capture.source.clone(),
            invalid_attempt,
            &fixture.request(vec![]).resource_policy,
            &AtomicBool::new(false),
        ),
        Err(NamespaceFileVerificationError::InvalidIdentity)
    ));
    let mut invalid_source = capture.source;
    invalid_source.revision = 0;
    assert!(matches!(
        NamespaceFileVerifier::new(
            &fixture.connection,
            fixture.root.path(),
            invalid_source,
            attempt(),
            &fixture.request(vec![]).resource_policy,
            &AtomicBool::new(false),
        ),
        Err(NamespaceFileVerificationError::InvalidIdentity)
    ));
}

#[test]
fn page_session_rejects_a_capture_from_another_case_before_opening_its_workspace() {
    let fixture = Fixture::new();
    let capture = fixture.source("raw-input", b"actual registered raw source");
    let mut mismatched = capture.source;
    mismatched.case_id = "another-case".into();
    assert!(matches!(
        RegisteredFileSession::open(
            &fixture.connection,
            &fixture.root.path().join("workspace-that-does-not-exist"),
            mismatched,
            &AtomicBool::new(false),
        ),
        Err(RegisteredFileSessionError::SourceMismatch)
    ));
}

#[test]
fn page_session_preserves_cancellation_and_registered_source_errors() {
    let fixture = Fixture::new();
    let capture = fixture.source("raw-input", b"actual registered raw source");
    assert!(matches!(
        RegisteredFileSession::open(
            &fixture.connection,
            fixture.root.path(),
            capture.source.clone(),
            &AtomicBool::new(true),
        ),
        Err(RegisteredFileSessionError::Access(
            TargetAccessError::Cancelled
        ))
    ));
    let mut missing = capture.source.clone();
    missing.source_id = "absent-source".into();
    assert!(matches!(
        RegisteredFileSession::open(
            &fixture.connection,
            fixture.root.path(),
            missing,
            &AtomicBool::new(false),
        ),
        Err(RegisteredFileSessionError::Database(_))
    ));
    assert!(matches!(
        RegisteredFileSession::open(
            &fixture.connection,
            fixture.root.path(),
            capture.source,
            &AtomicBool::new(false),
        ),
        Err(RegisteredFileSessionError::UnsupportedSource)
    ));
}
