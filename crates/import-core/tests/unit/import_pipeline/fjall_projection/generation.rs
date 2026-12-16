use super::*;
use persistence_source::store::PersistMode;
use persistence_source::store::SourceBuildLayout;
use persistence_source::store::SourceStore;
use persistence_source::test_fixtures::DatabaseConfig;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::WriteAction;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

#[test]
fn native_digest_page_cancellation_preserves_an_existing_generation_manifest() {
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/catalog-generation-cancellation");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::Builder::new().tempdir_in(workspace).unwrap();
    let layout = SourceBuildLayout::for_case_source(root.path(), "source", "first").unwrap();
    let store = SourceStore::open(layout.build_path(), DatabaseConfig::default()).unwrap();
    let actions = (0..8_300)
        .map(|index| WriteAction::Put {
            keyspace: KeyspaceName::CatalogRecords,
            key: format!("catalog-{index:05}").into_bytes(),
            value: vec![index as u8; 64],
        })
        .collect::<Vec<_>>();
    let receipt = store
        .database()
        .write_batch(&actions, PersistMode::SyncAll)
        .unwrap();
    let digest = hex::encode(receipt.batch_digest);
    drop(store);
    publish(
        GenerationPublication {
            layout: &layout,
            root: &layout.build_path(),
            existing: false,
            source_id: "source",
            attempt: "first",
            digest: &digest,
            cancel: &AtomicBool::new(false),
            deadline_unix_ms: None,
        },
        |_| {},
    )
    .unwrap();
    let path = layout.published_path();
    let manifest_path =
        path.join(persistence_source::test_fixtures::SOURCE_GENERATION_MANIFEST_FILE);
    let seal_path = path.join(persistence_source::test_fixtures::SOURCE_GENERATION_SEAL_FILE);
    let manifest = std::fs::read(&manifest_path).unwrap();
    let seal = std::fs::read(&seal_path).unwrap();
    let cancel = AtomicBool::new(false);
    let mut processed = 0;
    let result = publish(
        GenerationPublication {
            layout: &layout,
            root: &path,
            existing: true,
            source_id: "source",
            attempt: "second",
            digest: &digest,
            cancel: &cancel,
            deadline_unix_ms: None,
        },
        |progress| match progress {
            GenerationProgress::Verifying { records, .. } => {
                processed = records;
                cancel.store(true, Ordering::Release);
            }
            GenerationProgress::Verified => panic!("cancelled generation reached publication"),
        },
    );
    let error = result.unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::category(&error),
        domain::error::ErrorCategory::Cancelled
    );
    assert_eq!(processed, 4_096);
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(std::fs::read(&manifest_path).unwrap(), manifest);
    assert_eq!(std::fs::read(&seal_path).unwrap(), seal);
    let native = SourceStore::open(&path, DatabaseConfig::default()).unwrap();
    let mut verified = 0;
    let actual = persistence_source::store::verify_source_generation_with_control(
        &native,
        "source",
        &AtomicBool::new(false),
        |records, _| verified = records,
    )
    .unwrap();
    assert_eq!(verified, 8_300);
    assert_eq!(actual.attempt_id, "first");
    assert_eq!(actual.projection_batch_digest, digest);
}
