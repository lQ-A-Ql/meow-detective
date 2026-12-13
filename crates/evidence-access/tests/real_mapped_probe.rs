use domain::{structure::SourceCaptureRef, DataSourceId};
use evidence_access::datasource_service::{FrozenCollectionSource, ImageCollectionPlan};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use source_kernel::source_runtime::verification::VerificationBatch;
use std::{path::PathBuf, sync::atomic::AtomicBool};

#[test]
#[ignore = "requires explicit FORENSICS_ANALYSIS_CASE_ROOT and FORENSICS_ANALYSIS_SOURCE_ID"]
fn retained_derived_probe_preserves_registered_verification_identity() {
    let root = PathBuf::from(std::env::var_os("FORENSICS_ANALYSIS_CASE_ROOT").unwrap());
    let source = DataSourceId(std::env::var("FORENSICS_ANALYSIS_SOURCE_ID").unwrap());
    let connection =
        persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap();
    let case = persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&connection)
        .case_id(&source)
        .unwrap();
    let (revision, content) = SourceRevisionRepo::new(&connection)
        .current(&case.0, &source.0)
        .unwrap();
    let capture = SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    let cancel = AtomicBool::new(false);
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &connection,
        &root,
        &capture.source,
    )
    .unwrap();
    let frozen = FrozenCollectionSource::derived(&connection, &root, &capture, &cancel).unwrap();
    ImageCollectionPlan::probe_frozen(frozen.clone(), &cancel).unwrap();
    let batch = VerificationBatch::new(None).unwrap();
    let verified = frozen
        .verify_read_ranges(&connection, &root, &batch, &cancel)
        .unwrap()
        .unwrap();
    let receipt = verified.receipt();
    let evidence_access::source_runtime::collection_input::CollectionInput::MappedVersion(input) =
        frozen.identity()
    else {
        panic!("registered derived source requires mapped identity")
    };
    assert_eq!(receipt.source_revision, capture.source);
    assert_eq!(receipt.target_fingerprint, input.version.mapping_sha256);
    assert_eq!(receipt.dependency_revisions, input.dependency_revisions);
    assert_eq!(receipt.scope_fingerprint, scope.fingerprint());
    assert_eq!(receipt.generation_identity, scope.generation_identity());
    assert_eq!(receipt.bytes_verified, receipt.ranges.covered_bytes());
    assert_eq!(receipt.ranges.target_size(), input.logical_size);
    assert_eq!(
        receipt.verification,
        domain::structure::ReadVerification::ContentDigest
    );
    assert!(receipt.expected_sha256.is_none());
}
