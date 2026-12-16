use super::*;
use domain::error::ServiceErrorCategory;
use source_kernel::source_runtime::{BindingError, SourceInvalidated};

fn assert_changed(error: DigestServiceError) {
    assert!(
        matches!(error, DigestServiceError::EvidenceChanged),
        "{error:?}"
    );
    assert_eq!(error.code(), Some("evidence_changed"));
    assert_eq!(error.category(), domain::error::ErrorCategory::Security);
    assert!(error.user_message().unwrap().contains("refresh"));
    assert!(error.user_message().unwrap().contains("select"));
}

#[test]
fn an_already_expired_generation_uses_the_same_digest_error_contract() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let successor = fixture.successor(true);
    successor.publish(None);
    let error = list(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(reference)),
    )
    .unwrap_err();
    assert_changed(error);
}

#[test]
fn an_already_stale_revision_uses_the_same_digest_error_contract() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.conn);
    let (_, mut content) = revisions
        .current(&fixture.case.0, &fixture.source.source_id)
        .unwrap();
    content.acquisition_id = domain::structure::AcquisitionId("new-content-capture".into());
    let replacement = revisions
        .bind(&fixture.case.0, &fixture.source.source_id, &content, true)
        .unwrap();
    assert_ne!(replacement, fixture.source);
    let error = list(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(reference)),
    )
    .unwrap_err();
    assert_changed(error);
}

#[test]
fn catalog_scope_acquisition_preserves_a_typed_stale_revision_cause() {
    let fixture = Fixture::new();
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.conn);
    let (_, mut content) = revisions
        .current(&fixture.case.0, &fixture.source.source_id)
        .unwrap();
    content.acquisition_id = domain::structure::AcquisitionId("new-scope-capture".into());
    revisions
        .bind(&fixture.case.0, &fixture.source.source_id, &content, true)
        .unwrap();
    let error = crate::source_runtime::content::acquire_catalog_scope(
        &fixture.conn,
        fixture.root.path(),
        &fixture.source,
    )
    .err()
    .expect("the original revision is stale");
    assert!(
        matches!(&error, persistence_sqlite::DbError::Io(_)),
        "{error:?}"
    );
    assert_changed(error.into());
}

#[test]
fn typed_invalidation_survives_each_digest_owner_boundary() {
    use crate::file_service::FileServiceError;
    for error in [
        DigestServiceError::from(FileServiceError::Binding(BindingError::Changed)),
        DigestServiceError::from(FileServiceError::Binding(BindingError::Scope(
            std::io::Error::other(SourceInvalidated),
        ))),
        DigestServiceError::from(FileServiceError::Io(std::io::Error::other(
            SourceInvalidated,
        ))),
        DigestServiceError::from(FileServiceError::Db(persistence_sqlite::DbError::Io(
            std::io::Error::other(SourceInvalidated),
        ))),
        DigestServiceError::from(persistence_sqlite::DbError::Io(std::io::Error::other(
            SourceInvalidated,
        ))),
        DigestServiceError::from(std::io::Error::other(SourceInvalidated)),
        DigestServiceError::from(persistence_sqlite::DbError::SourceRevisionChanged),
    ] {
        assert_changed(error);
    }
}

#[test]
fn real_io_validation_and_database_failures_are_not_invalidation() {
    use crate::file_service::FileServiceError;
    for kind in [
        std::io::ErrorKind::PermissionDenied,
        std::io::ErrorKind::Unsupported,
        std::io::ErrorKind::InvalidData,
    ] {
        let error = DigestServiceError::from(FileServiceError::Io(std::io::Error::new(
            kind,
            "native evidence failure",
        )));
        assert_ne!(error.code(), Some("evidence_changed"));
        match error {
            DigestServiceError::File(FileServiceError::Io(cause)) => {
                assert_eq!(cause.kind(), kind);
                assert_eq!(cause.to_string(), "native evidence failure");
            }
            error => panic!("unexpected error category: {error:?}"),
        }
    }
    #[cfg(windows)]
    {
        let error = DigestServiceError::from(std::io::Error::from_raw_os_error(32));
        assert_ne!(error.code(), Some("evidence_changed"));
        assert!(
            matches!(error, DigestServiceError::File(FileServiceError::Io(cause))
            if cause.raw_os_error() == Some(32))
        );
    }
    for error in [
        FileServiceError::NotFound("source entry was never registered".into()),
        FileServiceError::InvalidInput("not a file reference".into()),
        FileServiceError::Unsupported("source has no catalog".into()),
        FileServiceError::Security("wrong case".into()),
        FileServiceError::Db(persistence_sqlite::DbError::System(
            "evidence changed is only text, not a typed cause".into(),
        )),
    ] {
        assert_ne!(
            DigestServiceError::from(error).code(),
            Some("evidence_changed")
        );
    }
    let error = DigestServiceError::from(persistence_sqlite::test_fixtures::operation_failure());
    assert!(matches!(error, DigestServiceError::Database(_)));
    assert_ne!(error.code(), Some("evidence_changed"));
}
