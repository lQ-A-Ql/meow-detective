use super::*;

#[test]
fn physical_file_binding_retains_catalog_identity_and_changes_scope_fingerprint() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let scope = source_kernel::source_runtime::SourceReadScope::acquire(
        fixture.root.path(),
        &fixture.source,
    )
    .unwrap();
    let old_fingerprint = scope.fingerprint().to_owned();
    let old_generation = scope.generation_identity().to_owned();
    let scope = crate::file_service::bind_file_content_scope(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case,
        &reference,
        scope,
    )
    .unwrap();
    assert_eq!(scope.generation_identity(), old_generation);
    assert_ne!(scope.fingerprint(), old_fingerprint);
    scope.validate_full().unwrap();
}

#[test]
fn binding_a_shared_scope_is_rejected_without_losing_the_original_guard() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let scope = source_kernel::source_runtime::SourceReadScope::acquire(
        fixture.root.path(),
        &fixture.source,
    )
    .unwrap();
    let original = scope.clone();
    let error = crate::file_service::bind_file_content_scope(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case,
        &reference,
        scope,
    )
    .err()
    .expect("a shared scope cannot acquire a new physical binding");
    assert!(matches!(
        error,
        crate::file_service::FileServiceError::Io(_)
    ));
    original.validate_full().unwrap();
}

#[test]
fn content_binding_rejects_foreign_cases_generations_and_roots() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let scope = || {
        source_kernel::source_runtime::SourceReadScope::acquire(
            fixture.root.path(),
            &fixture.source,
        )
        .unwrap()
    };
    let foreign = domain::CaseId("another-case".into());
    assert!(matches!(
        crate::file_service::bind_file_content_scope(
            &fixture.conn,
            fixture.root.path(),
            &foreign,
            &reference,
            scope(),
        ),
        Err(crate::file_service::FileServiceError::Security(_))
    ));
    let stale = domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(fixture.source.clone(), "a-different-catalog")
            .unwrap(),
        domain::FileEntryId("same-file".into()),
    )
    .unwrap();
    assert!(matches!(
        crate::file_service::bind_file_content_scope(
            &fixture.conn,
            fixture.root.path(),
            &fixture.case,
            &stale,
            scope(),
        ),
        Err(crate::file_service::FileServiceError::Binding(
            source_kernel::source_runtime::BindingError::Changed
        ))
    ));
    let another_root = tempfile::tempdir().unwrap();
    std::fs::write(another_root.path().join("app.db"), b"other root").unwrap();
    assert!(matches!(
        crate::file_service::bind_file_content_scope(
            &fixture.conn,
            another_root.path(),
            &fixture.case,
            &reference,
            scope(),
        ),
        Err(crate::file_service::FileServiceError::Security(_))
    ));
}
