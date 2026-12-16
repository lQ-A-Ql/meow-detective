use domain::DataSourcePlatform;
use persistence_source::store::pin_verified_immutable_catalog;
use persistence_source::store::seal_source_generation_with_control;
use persistence_source::store::source_generation_catalog_path;
use persistence_source::store::CatalogRecordStore;
use persistence_source::store::PersistMode;
use persistence_source::store::ScanDirection;
use persistence_source::store::SourceStore;
use persistence_source::test_fixtures::clone_catalog_generation_with_control;
use persistence_source::test_fixtures::clone_verified_generation_with_control;
use persistence_source::test_fixtures::DatabaseConfig;
use persistence_source::test_fixtures::KeyspaceName;
use std::sync::atomic::AtomicBool;

use super::fixture;

fn imported() -> fixture::Fixture {
    let mut fixture = fixture::Fixture::new();
    fixture.write("documents/evidence.txt", b"Collected directory evidence\n");
    fixture.import(DataSourcePlatform::Linux);
    fixture
}

fn original(fixture: &fixture::Fixture) -> std::sync::Arc<SourceStore> {
    persistence_source::SourceWriteSession::open_registered(
        &fixture.conn,
        &fixture.case_root,
        &fixture.source().id,
    )
    .unwrap()
    .require_store()
    .unwrap()
}

#[test]
fn catalog_update_clones_real_catalog_and_preserves_original_generation() {
    let fixture = imported();
    let source = original(&fixture);
    let id = &fixture.source().id.0;
    let cancel = AtomicBool::new(false);
    let manifest = pin_verified_immutable_catalog(&source, id, &cancel).unwrap();
    let root = CatalogRecordStore::from_source_store((*source).clone())
        .list_by_parent(
            &source.database().read_snapshot(),
            id,
            None,
            None,
            ScanDirection::Forward,
            10,
        )
        .unwrap()
        .records
        .remove(0);
    let target = clone_catalog_generation_with_control(
        &source,
        id,
        source
            .database()
            .path()
            .parent()
            .unwrap()
            .join("source.fjall.build.catalog-test"),
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    assert!(source_generation_catalog_path(target.database().path())
        .unwrap()
        .is_none());
    let catalog = CatalogRecordStore::from_source_store(target.clone());
    assert_eq!(catalog.file_count(&catalog.read_snapshot(), id).unwrap(), 1);
    let mut renamed = root.clone();
    renamed.name = "Reviewed directory".into();
    catalog.upsert(&renamed, PersistMode::SyncAll).unwrap();
    let receipt = target
        .write_raw(
            KeyspaceName::Meta,
            b"review-marker".to_vec(),
            b"complete".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    seal_source_generation_with_control(
        &target,
        id,
        "catalog-test",
        &hex::encode(receipt.batch_digest),
        &cancel,
        |_, _| {},
    )
    .unwrap();
    let updated = pin_verified_immutable_catalog(&target, id, &cancel).unwrap();
    assert_ne!(
        updated.immutable_data_digest,
        manifest.immutable_data_digest
    );
    assert_eq!(
        pin_verified_immutable_catalog(&source, id, &cancel).unwrap(),
        manifest
    );
    let prior = CatalogRecordStore::from_source_store((*source).clone());
    assert_eq!(
        prior.get(&prior.read_snapshot(), id, &root.id).unwrap(),
        Some(root)
    );
}

#[test]
fn catalog_update_from_analysis_generation_copies_catalog_and_current_mutable_records() {
    let fixture = imported();
    let source = original(&fixture);
    let id = &fixture.source().id.0;
    let cancel = AtomicBool::new(false);
    let directory = source.database().path().parent().unwrap();
    let (analysis, verified) = clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        id,
        directory.join("source.fjall.build.analysis-test"),
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    analysis
        .write_raw(
            KeyspaceName::Meta,
            b"analysis-marker".to_vec(),
            b"observed-value".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    verified.seal(&analysis, "analysis-test", &cancel).unwrap();
    let target = clone_catalog_generation_with_control(
        &analysis,
        id,
        directory.join("source.fjall.build.updated-test"),
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    assert_eq!(
        target
            .read_raw(
                &target.database().read_snapshot(),
                KeyspaceName::Meta,
                b"analysis-marker",
            )
            .unwrap(),
        Some(b"observed-value".to_vec()),
    );
    let catalog = CatalogRecordStore::from_source_store(target.clone());
    assert_eq!(catalog.file_count(&catalog.read_snapshot(), id).unwrap(), 1);
    assert!(source_generation_catalog_path(target.database().path())
        .unwrap()
        .is_none());
    assert!(matches!(
        pin_verified_immutable_catalog(&target, id, &cancel),
        Err(persistence_source::store::StorageError::MissingManifest(_)),
    ));
}

#[test]
fn catalog_update_rejects_cancelled_copy_and_another_source_identity() {
    let fixture = imported();
    let source = original(&fixture);
    let destination = source
        .database()
        .path()
        .parent()
        .unwrap()
        .join("source.fjall.build.rejected");
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        clone_catalog_generation_with_control(
            &source,
            &fixture.source().id.0,
            &destination,
            DatabaseConfig::default(),
            &cancelled,
            |_| {},
        ),
        Err(persistence_source::store::StorageError::Cancelled),
    ));
    assert!(!destination.exists());
    let result = clone_catalog_generation_with_control(
        &source,
        "another-source",
        &destination,
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(
        result,
        Err(persistence_source::store::StorageError::InvalidEnvelope(_))
    ));
    assert!(!destination.exists());
}

#[test]
fn catalog_publication_fence_rejects_a_real_mutable_write_after_copy() {
    let fixture = imported();
    let source = original(&fixture);
    let id = &fixture.source().id.0;
    let sequence = source.catalog_update_sequence().unwrap();
    let target = clone_catalog_generation_with_control(
        &source,
        id,
        source
            .database()
            .path()
            .parent()
            .unwrap()
            .join("source.fjall.build.race"),
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    source
        .write_raw(
            KeyspaceName::Meta,
            b"concurrent-analysis".to_vec(),
            b"retained-result".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(matches!(
        source.catalog_update_fence(sequence),
        Err(persistence_source::store::StorageError::WriteConflict),
    ));
    assert_eq!(
        source
            .read_raw(
                &source.database().read_snapshot(),
                KeyspaceName::Meta,
                b"concurrent-analysis"
            )
            .unwrap(),
        Some(b"retained-result".to_vec()),
    );
    assert_eq!(
        target
            .read_raw(
                &target.database().read_snapshot(),
                KeyspaceName::Meta,
                b"concurrent-analysis"
            )
            .unwrap(),
        None,
    );
}
