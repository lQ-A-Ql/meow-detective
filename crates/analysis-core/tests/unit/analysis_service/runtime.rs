use super::*;

#[test]
fn default_runtime_does_not_invent_bitlocker_capabilities() {
    let runtime = AnalysisSourceReadRuntime::default();
    assert!(runtime.bitlocker_runtime.is_none());
}

#[test]
fn configured_runtime_retains_the_shared_unlock_registry() {
    let registry = Arc::new(BitLockerUnlockRegistry::default());
    let runtime = AnalysisSourceReadRuntime::with_bitlocker_runtime(Arc::clone(&registry));

    assert!(runtime
        .bitlocker_runtime
        .as_ref()
        .is_some_and(|configured| Arc::ptr_eq(configured, &registry)));
}

#[test]
fn artifact_publication_rejects_revoked_import_generation_at_commit() {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/analysis-publication");
    std::fs::create_dir_all(&workspace).unwrap();
    let temp = tempfile::tempdir_in(workspace).unwrap();
    let path = temp.path().join("source.raw");
    std::fs::write(&path, [0; 512]).unwrap();
    let mut source = evidence_access::source_runtime::SourceRuntime::new(
        evidence_access::source_runtime::SourceIdentity {
            case_id: temp.path().to_string_lossy().into_owned(),
            data_source_id: domain::DataSourceId("source".into()),
            revision: 0,
            source_kind: domain::DataSourceKind::Raw,
            path: path.clone(),
        },
        evidence_access::source_runtime::open_factory(&path, &domain::DataSourceKind::Raw).unwrap(),
    );
    let publication = source.publication_lease();
    let mut connection = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    let result: persistence_sqlite::DbResult<()> =
        publication.with_case_fence(&mut connection, |connection| {
            connection.with_immediate_tx(|transaction| {
                use persistence_sqlite::repositories::AuditAction;
                use persistence_sqlite::repositories::AuditRepo;
                AuditRepo::new(transaction).log_in_transaction(
                    transaction,
                    None,
                    "analysis-test",
                    &AuditAction::ArtifactView,
                    Some("pending-result"),
                    "Pending analysis publication",
                )?;
                source.bump_generation();
                Ok(())
            })
        });
    assert!(result.is_err());
    assert!(publication.validate().is_err());
    assert_eq!(
        persistence_sqlite::repositories::AuditRepo::new(&connection)
            .count(None)
            .unwrap(),
        0
    );
}
