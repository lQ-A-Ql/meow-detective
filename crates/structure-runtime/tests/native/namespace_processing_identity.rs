use crate::{fixture, layers, namespace_processing};
#[path = "../../../persistence-source/tests/support/catalog_successor.rs"]
mod successor;

use namespace_processing::validate_namespace_for_processing;
use std::sync::atomic::AtomicBool;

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
    persistence_source::store::instrumentation::enable();
    persistence_source::store::instrumentation::reset();
    let second =
        validate_namespace_for_processing(fixture.root.path(), &source.source, &cancel).unwrap();
    let counters = persistence_source::store::instrumentation::snapshot();
    persistence_source::store::instrumentation::disable();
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
fn published_catalog_replacement_invalidates_the_previous_namespace_proof() {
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
    let first = validate_namespace_for_processing(
        fixture.root.path(),
        &source.source,
        &AtomicBool::new(false),
    )
    .unwrap();
    let mut entry = persistence_source::repositories::file_repo::FileRepo::new(&control)
        .find_by_id(&domain::FileEntryId("namespace-file-0".into()))
        .unwrap()
        .unwrap();
    entry.archive = true;
    successor::replace_file(&control, &entry);
    assert!(first.validate().is_err());
    let second = validate_namespace_for_processing(
        fixture.root.path(),
        &source.source,
        &AtomicBool::new(false),
    )
    .unwrap();
    second.validate().unwrap();
    assert_ne!(first.receipt().target_id, second.receipt().target_id);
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
    let (results, seal) =
        persistence_source::store::test_fixtures::clone_verified_generation_with_control(
            &original,
            &original.database().read_snapshot(),
            "namespace",
            path,
            persistence_source::store::test_fixtures::DatabaseConfig::default(),
            &cancel,
            |_| {},
        )
        .unwrap();
    results
        .write_raw(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            b"analysis".to_vec(),
            b"new result".to_vec(),
            persistence_source::store::PersistMode::SyncAll,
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
