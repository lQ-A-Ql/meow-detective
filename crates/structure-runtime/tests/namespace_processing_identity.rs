#[path = "support/core_runtime_fixture.rs"]
#[allow(dead_code)]
mod fixture;
#[path = "support/structure_layer_fixture.rs"]
mod layers;

use std::sync::atomic::AtomicBool;
#[path = "support/namespace_processing.rs"]
mod namespace_processing;
use namespace_processing::validate_namespace_for_processing;

#[test]
fn repeated_namespace_processing_reuses_verified_immutable_catalog_without_paging() {
    let fixture = fixture::Fixture::new();
    let source = layers::logical_source(
        &fixture,
        "namespace",
        &[("evidence/a.txt", b"actual evidence")],
    );
    let cancel = AtomicBool::new(false);
    let first =
        validate_namespace_for_processing(fixture.root.path(), &source.source, &cancel).unwrap();
    let store =
        persistence_source::runtime::open_source_read_only(fixture.root.path(), "namespace")
            .unwrap();
    let _held = store.read_handle();
    persistence_source::fjall::instrumentation::enable();
    persistence_source::fjall::instrumentation::reset();
    let second =
        validate_namespace_for_processing(fixture.root.path(), &source.source, &cancel).unwrap();
    let counters = persistence_source::fjall::instrumentation::snapshot();
    persistence_source::fjall::instrumentation::disable();
    assert_eq!(counters.scan_entries, 0);
    assert_eq!(first.receipt().target_id, second.receipt().target_id);
    assert_ne!(
        first.receipt().attempt.attempt_id,
        second.receipt().attempt.attempt_id
    );
    first.validate().unwrap();
    second.validate().unwrap();
    source_kernel::source_runtime::invalidate_source(
        &source.source.case_id,
        &source.source.source_id,
    );
    assert!(second.validate().is_err());
}

#[test]
fn changed_catalog_cannot_authorize_namespace_processing_with_its_previous_manifest() {
    let fixture = fixture::Fixture::new();
    let source = layers::logical_source(
        &fixture,
        "namespace",
        &[("evidence/a.txt", b"actual evidence")],
    );
    let control = persistence_source::control::open_source_db(
        fixture.root.path(),
        &domain::DataSourceId("namespace".into()),
    )
    .unwrap();
    let store = persistence_source::runtime::open_store_for_write(&control)
        .unwrap()
        .unwrap();
    let key = persistence_source::fjall::encode_key(
        "catalog.record",
        &[
            persistence_source::fjall::KeyPart::Text("namespace".into()),
            persistence_source::fjall::KeyPart::Text("namespace-file-0".into()),
        ],
    )
    .unwrap();
    store
        .write_raw(
            persistence_source::fjall::KeyspaceName::CatalogRecords,
            key,
            b"corrupt catalog bytes".to_vec(),
            persistence_source::fjall::PersistMode::SyncAll,
        )
        .unwrap();
    assert!(validate_namespace_for_processing(
        fixture.root.path(),
        &source.source,
        &AtomicBool::new(false)
    )
    .is_err());
}

#[test]
fn publishing_results_preserves_the_namespace_target_and_previous_scope() {
    let fixture = fixture::Fixture::new();
    let source = layers::logical_source(
        &fixture,
        "namespace",
        &[("evidence/a.txt", b"actual evidence")],
    );
    let cancel = AtomicBool::new(false);
    let first =
        validate_namespace_for_processing(fixture.root.path(), &source.source, &cancel).unwrap();
    let control = persistence_source::control::open_source_db(
        fixture.root.path(),
        &domain::DataSourceId("namespace".into()),
    )
    .unwrap();
    let original = persistence_source::runtime::require_source_store(&control).unwrap();
    let name = format!("source.fjall.build.analysis-{}", uuid::Uuid::new_v4());
    let path = original.database().path().parent().unwrap().join(&name);
    let (results, seal) = persistence_source::fjall::clone_verified_generation_with_control(
        &original,
        &original.database().read_snapshot(),
        "namespace",
        path,
        persistence_source::fjall::DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    results
        .write_raw(
            persistence_source::fjall::KeyspaceName::Meta,
            b"analysis".to_vec(),
            b"new result".to_vec(),
            persistence_source::fjall::PersistMode::SyncAll,
        )
        .unwrap();
    seal.seal(&results, &name, &cancel).unwrap();
    drop(results);
    persistence_source::control::generation::bind_generation(&control, &name).unwrap();
    first.validate().unwrap();
    let second =
        validate_namespace_for_processing(fixture.root.path(), &source.source, &cancel).unwrap();
    assert_eq!(first.receipt().target_id, second.receipt().target_id);
    assert_eq!(
        first.receipt().generation_identity,
        second.receipt().generation_identity
    );
    second.validate().unwrap();
}
