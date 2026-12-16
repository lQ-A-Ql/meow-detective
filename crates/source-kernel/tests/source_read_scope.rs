#[allow(dead_code)]
#[path = "support/namespace_snapshot.rs"]
mod fixture;
use source_kernel as kernel;

use std::{
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use domain::structure::{AcquisitionId, SourceRevisionContent};
use evidence_core::RawImageReader;
use persistence_source::{
    store::{self, test_fixtures},
    SourceReadAccess,
};
use persistence_sqlite::{
    repositories::source_revision_repo::SourceRevisionRepo,
    test_fixtures::source_kernel::replace_registered_source_path, CaseReadAccess,
};
use source_kernel::source_runtime::{read_scope::SourceReadScope, SourceInvalidated};

use fixture::Fixture;

fn physical(fixture: &Fixture) -> (SourceReadScope, PathBuf) {
    let path = fixture.root.path().join("scope-backing.raw");
    std::fs::write(&path, [0x31; 8192]).unwrap();
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source)
        .unwrap()
        .with_backing_files(std::slice::from_ref(&path))
        .unwrap();
    (scope, path)
}

fn replace_bytes(path: &Path) {
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(&[0x72; 8192]).unwrap();
    file.sync_all().unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
}

fn assert_invalidated(error: std::io::Error) {
    assert!(error
        .get_ref()
        .is_some_and(|cause| cause.is::<SourceInvalidated>()));
}

fn clone_generation(fixture: &Fixture, name: &str) -> PathBuf {
    let control = fixture.control();
    let previous = control.generation_name().unwrap();
    let source = control.require_store().unwrap();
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
    persistence_source::control::generation::bind_generation_if_current(&control, &previous, name)
        .unwrap();
    target
}

fn publish_changed_catalog(fixture: &Fixture, name: &str) {
    let control = fixture.control();
    let previous = control.generation_name().unwrap();
    let source = control.require_store().unwrap();
    let target = source.database().path().parent().unwrap().join(name);
    let cancel = AtomicBool::new(false);
    let successor = test_fixtures::clone_catalog_generation_with_control(
        &source,
        &fixture.source.source_id,
        target,
        test_fixtures::DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    let mut changed = fixture::entry(1, None, false);
    changed.data_source_id = domain::DataSourceId(fixture.source.source_id.clone());
    store::CatalogRecordStore::from_source_store(successor.clone())
        .upsert(
            &persistence_source::repositories::file_repo::file_record(&changed),
            store::PersistMode::SyncAll,
        )
        .unwrap();
    let source_id = &fixture.source.source_id;
    let key = test_fixtures::encode_key(
        "projection",
        &[test_fixtures::KeyPart::Text(source_id.clone())],
    )
    .unwrap();
    let marker = test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    let receipt = successor
        .write_envelope(
            test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            store::PersistMode::SyncAll,
        )
        .unwrap();
    store::seal_source_generation_with_control(
        &successor,
        source_id,
        name,
        &hex::encode(receipt.batch_digest),
        &cancel,
        |_, _| {},
    )
    .unwrap();
    store::pin_verified_immutable_catalog(&successor, source_id, &cancel).unwrap();
    persistence_source::control::generation::bind_generation_if_current(&control, &previous, name)
        .unwrap();
}

#[test]
fn lease_checks_share_discovered_physical_failure_without_rechecking_file_identity() {
    let fixture = Fixture::new(1);
    let (scope, path) = physical(&fixture);
    let worker = scope.fork().unwrap();
    replace_bytes(&path);
    scope.validate_lease().unwrap();
    worker.validate_lease().unwrap();
    assert_invalidated(scope.validate_physical().unwrap_err());
    assert_invalidated(scope.validate_lease().unwrap_err());
    assert_invalidated(worker.validate_lease().unwrap_err());
    assert_invalidated(worker.validate_epoch().unwrap_err());
}

#[test]
fn adding_backing_files_preserves_validation_of_the_original_group() {
    let fixture = Fixture::new(1);
    let (scope, first) = physical(&fixture);
    let previous = scope.fingerprint().to_owned();
    let second = fixture.root.path().join("second-backing.raw");
    std::fs::write(&second, [0x42; 8192]).unwrap();
    let scope = scope
        .with_backing_files(std::slice::from_ref(&second))
        .unwrap();
    assert_ne!(scope.fingerprint(), previous);
    scope.validate_cached().unwrap();
    scope.validate_full().unwrap();
    replace_bytes(&first);
    assert_eq!(std::fs::read(&second).unwrap(), [0x42; 8192]);
    assert_invalidated(scope.validate_cached().unwrap_err());
    assert_invalidated(scope.validate_full().unwrap_err());
    assert_invalidated(scope.validate_lease().unwrap_err());
}

#[test]
fn fork_retains_each_backing_group_after_the_original_scope_is_dropped() {
    for selected in [0, 1] {
        let fixture = Fixture::new(1);
        let (scope, first) = physical(&fixture);
        let second = fixture.root.path().join("second-backing.raw");
        std::fs::write(&second, [0x42; 8192]).unwrap();
        let scope = scope
            .with_backing_files(std::slice::from_ref(&second))
            .unwrap();
        let expected = scope.fingerprint().to_owned();
        let worker = scope.fork().unwrap();
        assert_eq!(worker.fingerprint(), expected);
        worker.validate_cached().unwrap();
        worker.validate_full().unwrap();
        drop(scope);
        let paths = [first, second];
        replace_bytes(&paths[selected]);
        assert_invalidated(worker.validate_cached().unwrap_err());
        assert_invalidated(worker.validate_full().unwrap_err());
        assert_invalidated(worker.validate_lease().unwrap_err());
    }
}

#[test]
fn default_stream_rejects_external_physical_change_and_clears_entire_output() {
    let fixture = Fixture::new(1);
    let (scope, path) = physical(&fixture);
    let mut reader = scope
        .wrap(Box::new(RawImageReader::open(&path).unwrap()))
        .unwrap();
    let mut bytes = [0xa5; 64];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0x31; 64]);
    replace_bytes(&path);
    bytes.fill(0xa5);
    assert_invalidated(reader.read(&mut bytes).unwrap_err());
    assert_eq!(bytes, [0; 64]);
    bytes.fill(0xa5);
    assert_invalidated(
        reader
            .read_with_control(&mut bytes, &AtomicBool::new(false), None)
            .unwrap_err(),
    );
    assert_eq!(bytes, [0; 64]);
}

#[test]
fn bounded_internal_reader_keeps_external_validation_at_its_range_boundary() {
    let fixture = Fixture::new(1);
    let (scope, path) = physical(&fixture);
    let mut reader = scope
        .wrap_for_bounded_read(Box::new(RawImageReader::open(&path).unwrap()))
        .unwrap();
    scope.validate_cached().unwrap();
    let mut bytes = [0xa5; 64];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0x31; 64]);
    replace_bytes(&path);
    scope.validate_lease().unwrap();
    assert_invalidated(reader.validate_read_scope().unwrap_err());
    bytes.fill(0xa5);
    assert_invalidated(reader.read(&mut bytes).unwrap_err());
    assert_eq!(bytes, [0; 64]);
}

#[test]
fn controlled_stream_preserves_cancellation_and_clears_entire_output() {
    let fixture = Fixture::new(1);
    let (scope, path) = physical(&fixture);
    let mut reader = scope
        .wrap(Box::new(RawImageReader::open(&path).unwrap()))
        .unwrap();
    let mut bytes = [0xa5; 64];
    let error = reader
        .read_with_control(&mut bytes, &AtomicBool::new(true), None)
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(bytes, [0; 64]);
}

#[test]
fn case_registration_changes_are_observed_by_each_worker_connection() {
    let fixture = Fixture::new(1);
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source).unwrap();
    let worker = scope.fork().unwrap();
    replace_registered_source_path(
        &fixture.case,
        &fixture.source.source_id,
        Path::new("changed-source"),
    )
    .unwrap();
    scope.validate_lease().unwrap();
    worker.validate_lease().unwrap();
    assert_invalidated(scope.validate_cached().unwrap_err());
    assert_invalidated(worker.validate_cached().unwrap_err());
    assert_invalidated(scope.validate_full().unwrap_err());
}

#[test]
fn control_generation_rebinding_preserves_only_identical_catalog_content() {
    let fixture = Fixture::new(1);
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source).unwrap();
    let worker = scope.fork().unwrap();
    let case_version = fixture.case.data_version().unwrap();
    clone_generation(&fixture, "source.fjall.build.same-content");
    assert_eq!(fixture.case.data_version().unwrap(), case_version);
    scope.validate_cached().unwrap();
    worker.validate_cached().unwrap();
    scope.validate_cached().unwrap();
    clone_generation(&fixture, "source.fjall.build.next-content");
    scope.validate_full().unwrap();
    publish_changed_catalog(&fixture, "source.fjall.build.changed-catalog");
    assert_eq!(fixture.case.data_version().unwrap(), case_version);
    assert_invalidated(scope.validate_cached().unwrap_err());
    assert_invalidated(worker.validate_cached().unwrap_err());
}

#[test]
fn exact_control_reader_remains_on_its_captured_generation_after_rebinding() {
    let fixture = Fixture::new(1);
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source).unwrap();
    let captured = scope.generation_name().unwrap().to_owned();
    let reader = scope.open_control_reader().unwrap();
    assert_eq!(reader.generation_name().unwrap(), captured);
    assert!(!reader.is_autocommit());
    clone_generation(&fixture, "source.fjall.build.reader-successor");
    assert_ne!(fixture.control().generation_name().unwrap(), captured);
    scope.validate_full().unwrap();
    let reopened = scope.open_control_reader().unwrap();
    for pinned in [&reader, &reopened] {
        assert_eq!(pinned.generation_name().unwrap(), captured);
        assert_eq!(
            pinned
                .require_store()
                .unwrap()
                .path()
                .file_name()
                .unwrap()
                .to_str(),
            Some(captured.as_str()),
        );
        assert!(
            persistence_source::repositories::file_repo::FileRepo::new(pinned)
                .find_by_id(&domain::FileEntryId("entry-000000".into()))
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn published_generation_scope_remains_bound_after_the_source_revision_changes() {
    let fixture = Fixture::new(1);
    let current = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &fixture.source.source_id,
    )
    .unwrap();
    let generation = current
        .source_root()
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap()
        .to_owned();
    drop(current);
    let control = fixture.control();
    let replacement = fixture
        .root
        .path()
        .join("sources")
        .join(&fixture.source.source_id)
        .join("source.fjall.build.published-read");
    let source_store = control.require_store().unwrap();
    let cancel = AtomicBool::new(false);
    let (successor, receipt) = test_fixtures::clone_verified_generation_with_control(
        &source_store,
        &source_store.database().read_snapshot(),
        &fixture.source.source_id,
        &replacement,
        test_fixtures::DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    receipt.seal(&successor, "published-read", &cancel).unwrap();
    persistence_source::control::generation::bind_generation_if_current(
        &control,
        &generation,
        "source.fjall.build.published-read",
    )
    .unwrap();
    drop(successor);
    drop(source_store);
    drop(control);
    SourceRevisionRepo::new(&fixture.case)
        .bind(
            &fixture.source.case_id,
            &fixture.source.source_id,
            &SourceRevisionContent::observed(
                AcquisitionId("published-read-revision".into()),
                128,
                Some("metadata-v2:published-read-revision".into()),
            ),
            true,
        )
        .unwrap();
    let handle = persistence_source::runtime::open_source_generation_read_only(
        fixture.root.path(),
        &fixture.source.source_id,
        &generation,
    )
    .unwrap();
    let identity = serde_json::json!({
        "immutable": handle
            .generation_manifest(&fixture.source.source_id)
            .unwrap()
            .immutable_data_digest,
    })
    .to_string();
    let scope = SourceReadScope::acquire_published_generation(
        fixture.root.path(),
        &fixture.source,
        std::slice::from_ref(&fixture.source),
        &generation,
        &identity,
    )
    .unwrap();
    scope.validate_full().unwrap();
    assert_eq!(scope.generation_identity(), identity);
    let reader = scope.open_control_reader().unwrap();
    assert_eq!(reader.generation_name().unwrap(), generation);
    assert_eq!(
        reader
            .require_store()
            .unwrap()
            .path()
            .file_name()
            .unwrap()
            .to_str(),
        Some(generation.as_str()),
    );
}

#[test]
fn unchanged_database_versions_do_not_hide_pinned_or_current_generation_file_changes() {
    let fixture = Fixture::new(1);
    let scope = SourceReadScope::acquire(fixture.root.path(), &fixture.source).unwrap();
    let original = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &fixture.source.source_id,
    )
    .unwrap()
    .source_root()
    .to_owned();
    let current = clone_generation(&fixture, "source.fjall.build.seal-window");
    scope.validate_cached().unwrap();
    let control = fixture.control();
    for path in [original, current] {
        for name in [
            test_fixtures::SOURCE_GENERATION_SEAL_FILE,
            test_fixtures::SOURCE_GENERATION_MANIFEST_FILE,
        ] {
            let case_version = fixture.case.data_version().unwrap();
            let control_version = control.data_version().unwrap();
            let marker = path.join(name);
            let expected = std::fs::read(&marker).unwrap();
            std::fs::write(&marker, b"invalid-generation-marker").unwrap();
            assert!(scope.validate_cached().is_err());
            assert!(scope.validate_cached().is_err());
            assert_eq!(fixture.case.data_version().unwrap(), case_version);
            assert_eq!(control.data_version().unwrap(), control_version);
            std::fs::write(marker, expected).unwrap();
            scope.validate_cached().unwrap();
        }
    }
}

#[test]
fn eof_and_seek_still_reject_revoked_direct_streams() {
    let fixture = Fixture::new(1);
    let (scope, path) = physical(&fixture);
    let mut reader = scope
        .wrap(Box::new(RawImageReader::open(&path).unwrap()))
        .unwrap();
    reader.seek(SeekFrom::End(0)).unwrap();
    source_kernel::source_runtime::lease::invalidate_source(
        &fixture.source.case_id,
        &fixture.source.source_id,
    );
    assert_invalidated(reader.read(&mut []).unwrap_err());
    assert_invalidated(reader.seek(SeekFrom::End(0)).unwrap_err());
}
