use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use persistence_source::{
    publication::generation::{
        active_generation_root, publish_generation, GenerationProgress, GenerationPublication,
        GenerationPublicationError,
    },
    runtime::ReadWriteStorageRuntime,
    store::{
        test_fixtures::{encode_key, DatabaseConfig, KeyPart, KeyspaceName, VersionedEnvelope},
        PersistMode, SourceBuildLayout, SourceStore,
    },
};

fn workspace() -> tempfile::TempDir {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/source-generation-publication");
    std::fs::create_dir_all(&directory).unwrap();
    tempfile::tempdir_in(directory).unwrap()
}

fn prepare(layout: &SourceBuildLayout) -> String {
    let store = SourceStore::open(layout.build_path(), DatabaseConfig::default()).unwrap();
    let key = encode_key(
        "catalog.publication-test",
        &[KeyPart::Text("record".into())],
    )
    .unwrap();
    let receipt = store
        .write_envelope(
            KeyspaceName::CatalogRecords,
            key,
            &VersionedEnvelope::new(
                "publication-test",
                1,
                "record",
                "source",
                1,
                b"catalog".to_vec(),
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    hex::encode(receipt.batch_digest)
}

fn request<'input>(
    layout: &'input SourceBuildLayout,
    root: &'input Path,
    digest: &'input str,
    cancel: &'input AtomicBool,
) -> GenerationPublication<'input> {
    GenerationPublication {
        layout,
        root,
        existing: false,
        source_id: "source",
        attempt: "first",
        digest,
        cancel,
        deadline_unix_ms: None,
    }
}

#[test]
fn publication_owns_seal_durability_and_directory_handoff() {
    let workspace = workspace();
    let layout = SourceBuildLayout::for_case_source(workspace.path(), "source", "first").unwrap();
    let digest = prepare(&layout);
    let root = layout.build_path();
    assert_eq!(active_generation_root(&layout), (false, root.clone()));
    let mut verified_records = 0;
    let mut finished = 0;
    publish_generation(
        request(&layout, &root, &digest, &AtomicBool::new(false)),
        |update| match update {
            GenerationProgress::Verifying { records, .. } => verified_records = records,
            GenerationProgress::Verified => finished += 1,
        },
    )
    .unwrap();
    assert_eq!(verified_records, 1);
    assert_eq!(finished, 1);
    assert!(!root.exists());
    assert_eq!(
        active_generation_root(&layout),
        (true, layout.published_path())
    );
    let source = SourceStore::open(layout.published_path(), DatabaseConfig::default()).unwrap();
    let manifest = persistence_source::store::verify_source_generation_with_control(
        &source,
        "source",
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    assert_eq!(manifest.attempt_id, "first");
    assert_eq!(manifest.projection_batch_digest, digest);
}

#[test]
fn initial_in_place_seal_keeps_physical_metadata_readable() {
    let workspace = workspace();
    let layout = SourceBuildLayout::for_case_source(workspace.path(), "source", "first").unwrap();
    let digest = prepare(&layout);
    let root = layout.published_path();
    std::fs::rename(layout.build_path(), &root).unwrap();
    let reader = persistence_source::runtime::open_source_store_at_path(&root).unwrap();
    let cancel = AtomicBool::new(false);
    let publication = || GenerationPublication {
        existing: true,
        ..request(&layout, &root, &digest, &cancel)
    };
    let mut verified = false;
    publish_generation(publication(), |update| {
        if let GenerationProgress::Verifying { .. } = update {
            let concurrent = persistence_source::runtime::open_source_store_at_path(&root).unwrap();
            assert!(std::sync::Arc::ptr_eq(&concurrent, &reader));
            verified = true;
        }
    })
    .unwrap();
    assert!(verified);
    let manifest = persistence_source::store::verify_source_generation_with_control(
        &reader,
        "source",
        &cancel,
        |_, _| {},
    )
    .unwrap();
    assert_eq!(manifest.projection_batch_digest, digest);
    assert!(matches!(
        publish_generation(publication(), |_| {}),
        Err(GenerationPublicationError::InUse)
    ));
}

#[test]
fn cancellation_after_verification_keeps_build_unpublished() {
    let workspace = workspace();
    let layout = SourceBuildLayout::for_case_source(workspace.path(), "source", "first").unwrap();
    let digest = prepare(&layout);
    let root = layout.build_path();
    let cancel = AtomicBool::new(false);
    let result = publish_generation(request(&layout, &root, &digest, &cancel), |update| {
        if matches!(update, GenerationProgress::Verified) {
            cancel.store(true, Ordering::Release);
        }
    });
    assert!(matches!(result, Err(GenerationPublicationError::Cancelled)));
    assert!(root.is_dir());
    assert!(!layout.published_path().exists());
}

#[test]
fn path_mismatch_and_expired_deadline_do_not_create_generations() {
    let workspace = workspace();
    let layout = SourceBuildLayout::for_case_source(workspace.path(), "source", "first").unwrap();
    let other = workspace.path().join("other");
    let digest = "a".repeat(64);
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        publish_generation(request(&layout, &other, &digest, &cancel), |_| {}),
        Err(GenerationPublicationError::PathMismatch),
    ));
    let root = layout.build_path();
    let mut expired = request(&layout, &root, &digest, &cancel);
    expired.deadline_unix_ms = Some(0);
    assert!(matches!(
        publish_generation(expired, |_| {}),
        Err(GenerationPublicationError::DeadlineExceeded),
    ));
    assert!(!root.exists());
    assert!(!other.exists());
}

#[test]
fn live_storage_handle_prevents_generation_publication() {
    let workspace = workspace();
    let layout = SourceBuildLayout::for_case_source(workspace.path(), "source", "first").unwrap();
    let digest = prepare(&layout);
    let root = layout.build_path();
    let pinned = ReadWriteStorageRuntime::open(&root).unwrap();
    assert!(matches!(
        publish_generation(
            request(&layout, &root, &digest, &AtomicBool::new(false)),
            |_| {}
        ),
        Err(GenerationPublicationError::InUse),
    ));
    assert!(root.is_dir());
    assert!(!layout.published_path().exists());
    drop(pinned);
    publish_generation(
        request(&layout, &root, &digest, &AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert!(layout.published_path().is_dir());
}

#[test]
fn live_detail_store_prevents_generation_publication() {
    let workspace = workspace();
    let source = domain::DataSourceId("source".into());
    let control = persistence_source::control::open_source_db(workspace.path(), &source).unwrap();
    let layout = SourceBuildLayout::for_case_source(workspace.path(), "source", "first").unwrap();
    let digest = prepare(&layout);
    persistence_source::control::generation::bind_generation(&control, "source.fjall.build.first")
        .unwrap();
    let held = persistence_source::runtime::require_source_store(&control).unwrap();
    drop(control);
    let root = layout.build_path();
    assert!(matches!(
        publish_generation(
            request(&layout, &root, &digest, &AtomicBool::new(false)),
            |_| {}
        ),
        Err(GenerationPublicationError::InUse),
    ));
    drop(held);
    publish_generation(
        request(&layout, &root, &digest, &AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert!(layout.published_path().is_dir());
}

#[test]
fn close_guard_blocks_shared_opens_and_allows_exclusive_publication() {
    let workspace = workspace();
    let layout = SourceBuildLayout::for_case_source(workspace.path(), "source", "first").unwrap();
    let digest = prepare(&layout);
    let root = layout.build_path();
    let guard = persistence_source::runtime::close_source_store_at_path(&root)
        .unwrap()
        .expect("no live handle must admit the close guard");
    assert!(
        persistence_source::runtime::close_source_store_at_path(&root)
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        persistence_source::runtime::ReadWriteStorageRuntime::open(&root),
        Err(persistence_source::runtime::StorageRuntimeError::SourceClosing(_)),
    ));
    let exclusive = guard.open_exclusive(DatabaseConfig::default()).unwrap();
    drop(exclusive);
    drop(guard);
    publish_generation(
        request(&layout, &root, &digest, &AtomicBool::new(false)),
        |_| {},
    )
    .unwrap();
    assert!(layout.published_path().is_dir());
}
