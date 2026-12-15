use std::sync::atomic::AtomicBool;

use persistence_source::store::{self, test_fixtures};
use source_kernel::source_runtime::namespace_snapshot::FileNamespaceSnapshot;

use super::{query, Fixture, PAGE_BYTES};

fn open(fixture: &Fixture) -> FileNamespaceSnapshot {
    FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        query(1),
        None,
        PAGE_BYTES,
    )
    .unwrap()
}

fn publish_analysis_clone(fixture: &Fixture, name: &str) -> store::SourceGenerationManifest {
    let control = fixture.control();
    let previous = persistence_source::control::generation::generation_name(&control).unwrap();
    let source = persistence_source::runtime::require_source_store(&control).unwrap();
    let target = source.database().path().parent().unwrap().join(name);
    let cancel = AtomicBool::new(false);
    let (cloned, receipt) = test_fixtures::clone_verified_generation_with_control(
        &source,
        &source.database().read_snapshot(),
        &fixture.source.source_id,
        &target,
        test_fixtures::DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    receipt.seal(&cloned, name, &cancel).unwrap();
    let manifest =
        store::read_source_generation_manifest(&cloned, &fixture.source.source_id).unwrap();
    persistence_source::control::generation::bind_generation_if_current(&control, &previous, name)
        .unwrap();
    manifest
}

#[test]
fn immutable_catalog_snapshot_and_checkpoint_survive_analysis_generation_rebinding() {
    let fixture = Fixture::new(3);
    let mut original = open(&fixture);
    let snapshot_id = original.snapshot_id().to_owned();
    let identity = original
        .verified_catalog_identity(&AtomicBool::new(false))
        .unwrap();
    let first = original.page(None).unwrap();
    let checkpoint = original.checkpoint(&first).unwrap();
    let expected = original.page(first.next_cursor.as_deref()).unwrap();
    let first_manifest =
        publish_analysis_clone(&fixture, "source.fjall.build.analysis-namespace-first");
    assert_eq!(
        identity["immutableDataDigest"],
        first_manifest.immutable_data_digest
    );
    assert_eq!(
        identity["projectionBatchDigest"],
        first_manifest.projection_batch_digest
    );
    assert_ne!(first_manifest.attempt_id, "catalog-import");
    let mut reopened = open(&fixture);
    assert_eq!(reopened.snapshot_id(), snapshot_id);
    assert_eq!(reopened.query_sha256(), original.query_sha256());
    assert_eq!(reopened.page(None).unwrap().page_sha256, first.page_sha256);
    let mut resumed = FileNamespaceSnapshot::resume_from_checkpoint(
        fixture.root.path(),
        fixture.source.clone(),
        query(1),
        None,
        PAGE_BYTES,
        &checkpoint,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(resumed.page(None).unwrap()).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
    let second_manifest =
        publish_analysis_clone(&fixture, "source.fjall.build.analysis-namespace-second");
    assert_ne!(first_manifest.attempt_id, second_manifest.attempt_id);
    assert_eq!(
        first_manifest.immutable_data_digest,
        second_manifest.immutable_data_digest
    );
    assert_eq!(open(&fixture).snapshot_id(), snapshot_id);
    original.validate_current().unwrap();
    reopened.validate_current().unwrap();
    resumed.validate_current().unwrap();
}
