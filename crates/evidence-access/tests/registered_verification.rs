#[path = "support/isolated_process.rs"]
mod isolated_process;
#[cfg(windows)]
#[path = "support/leaf_host_domain.rs"]
mod leaf_host_domain;
#[path = "registered/operation_session.rs"]
mod operation_session;
#[path = "support/registered_lvm.rs"]
mod registered_lvm;
#[path = "support/registered_md.rs"]
mod registered_md;
#[path = "../../persistence-source/tests/support/catalog_successor.rs"]
pub mod successor;
#[path = "support/registered_verification.rs"]
mod support;
use evidence_access as evidence;

use std::{
    io::{Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};

use evidence_access::structure_access::{
    open_verified_view, plan_registered_access, verify_registered_access, RegisteredAccessRequest,
};
use evidence_core::EvidenceReader;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use serde::Serialize;
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::invalidate_case;
use source_kernel::source_runtime::invalidate_source;
use source_kernel::source_runtime::SourcePublicationLease;
use source_kernel::source_runtime::SourceReadScope;
use source_kernel::source_runtime::VerificationBatch;
use source_kernel::source_runtime::VerificationRequest;
use support::registered_source::{bytes, seal};
use support::{attempt, demand, Fixture};

fn replace_raw_bytes(path: &std::path::Path) {
    use std::io::Write;
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(&[0xff; 64]).unwrap();
    file.sync_all().unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
}

#[test]
fn registered_collection_binds_the_acquisition_and_rejects_a_replaced_revision() {
    use domain::structure::{AcquisitionId, SourceCaptureRef};
    use evidence_access::datasource_service::{CollectionPlanError, FrozenCollectionSource};
    use persistence_sqlite::repositories::SourceRevisionRepo;

    let fixture = Fixture::new();
    let source = fixture.source("collection", &bytes(), &[]);
    let revision = SourceRevisionRepo::new(&fixture.conn)
        .current_content(&source)
        .unwrap();
    let capture = SourceCaptureRef::new(source, revision.acquisition_id).unwrap();
    let open = |capture: &SourceCaptureRef| {
        FrozenCollectionSource::registered(
            &fixture.conn,
            fixture.root.path(),
            capture,
            &AtomicBool::new(false),
        )
    };
    let frozen = open(&capture).unwrap();
    assert_eq!(
        frozen.source().source_path,
        fixture.path("collection").canonicalize().unwrap()
    );
    assert_eq!(frozen.identity().logical_size(), revision.logical_size);
    drop(frozen);
    let foreign =
        SourceCaptureRef::new(capture.source.clone(), AcquisitionId("other".into())).unwrap();
    assert!(matches!(
        open(&foreign),
        Err(CollectionPlanError::MemberMismatch)
    ));
    fixture.revise(&capture.source);
    assert!(open(&capture).is_err());
}

#[test]
fn registered_raw_view_rejects_content_changes_with_unchanged_length_and_mtime() {
    let fixture = Fixture::new();
    let original = bytes();
    let source = fixture.source("view-integrity", &original, &[]);
    let cancel = AtomicBool::new(false);
    let plan = plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand(&source, original.len() as u64, &[(0, 64)], "preview"),
            file_id: None,
        },
        &cancel,
    )
    .unwrap();
    let mut view = open_verified_view(plan, &cancel).unwrap();
    replace_raw_bytes(&fixture.path("view-integrity"));
    assert!(view.read_exact(&mut [0; 64]).is_err());
}

#[test]
fn registered_raw_receipt_rejects_changed_physical_bytes_in_the_same_owner_window() {
    let fixture = Fixture::new();
    let original = bytes();
    let source = fixture.source("receipt-integrity", &original, &[]);
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let cancel = AtomicBool::new(false);
    let requested = demand(&source, original.len() as u64, &[(0, 64)], "preview");
    let expected = hex::encode(Sha256::digest(&original[..64]));
    let verify = || {
        verify_registered_access(
            &fixture.conn,
            fixture.root.path(),
            RegisteredAccessRequest {
                demand: requested.clone(),
                file_id: None,
            },
            &batch,
            "registered-source/1",
            Some(&expected),
            false,
            &cancel,
        )
    };
    let proof = verify().unwrap();
    replace_raw_bytes(&fixture.path("receipt-integrity"));
    assert!(verify().is_err());
    assert!(proof.validate().is_err());
}

#[test]
fn registered_ranges_match_source_bytes_and_receipt_covers_every_declared_byte() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let demand = demand(
        &source,
        bytes.len() as u64,
        &[(3, 100), (1024, 4000)],
        "preview",
    );
    let oracle = [&bytes[3..103], &bytes[1024..5024]].concat();
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let proof = verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand.clone(),
            file_id: None,
        },
        &batch,
        "registered-source/1",
        Some(&hex::encode(Sha256::digest(&oracle))),
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(proof.receipt().bytes_verified, 4100);
    assert_eq!(proof.receipt().ranges, demand.ranges);
    assert_eq!(proof.receipt().attempt, attempt());
    let plan = plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand,
            file_id: None,
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut reader = open_verified_view(plan, &cancel).unwrap();
    let mut output = Vec::new();
    reader.read_to_end(&mut output).unwrap();
    assert_eq!(output, oracle);
    reader.seek(SeekFrom::Start(100)).unwrap();
    let mut byte = [0];
    reader.read_exact(&mut byte).unwrap();
    assert_eq!(byte[0], bytes[1024]);
    let json = serde_json::to_string(proof.receipt()).unwrap();
    assert_eq!(
        serde_json::from_str::<domain::structure::VerificationReceipt>(&json).unwrap(),
        *proof.receipt()
    );
}

#[test]
fn more_than_4096_actual_ranges_release_unused_receipts_and_preserve_the_first_publication_guard() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("paged-receipts", &bytes, &[]);
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &fixture.conn,
        fixture.root.path(),
        &source,
    )
    .unwrap();
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let cancel = AtomicBool::new(false);
    let mut first_guard = None;
    let mut receipts = std::collections::BTreeSet::new();
    let path = fixture.path("paged-receipts");
    let mut opened = 0;
    for offset in 0..4097 {
        let expected = hex::encode(Sha256::digest(&bytes[offset..offset + 1]));
        let demand = demand(
            &source,
            bytes.len() as u64,
            &[(offset as u64, 1)],
            "paged-read",
        );
        let proof = batch
            .verify(
                scope.clone(),
                VerificationRequest {
                    demand: &demand,
                    adapter_version: "raw/1",
                    policy_version: evidence_access::structure_access::REGISTERED_READ_POLICY,
                    expected_sha256: Some(&expected),
                    fresh: false,
                    selected_plan: None,
                },
                &cancel,
                || {
                    opened += 1;
                    Ok(support::raw(&path))
                },
            )
            .unwrap();
        assert_eq!(proof.receipt().bytes_verified, 1);
        assert_eq!(proof.receipt().output_sha256, expected);
        assert!(receipts.insert(proof.receipt().id.clone()));
        if offset == 0 {
            first_guard = Some(proof.publication_guard());
        }
        drop(proof);
        if offset % 32 == 31 {
            batch.release_unused().unwrap();
            assert_eq!(batch.stats().unwrap().retained_receipts, 0);
        }
        assert!(batch.stats().unwrap().retained_receipts <= 32);
    }
    batch.release_unused().unwrap();
    let stats = batch.stats().unwrap();
    assert_eq!(stats.verified_bytes, 4097);
    assert_eq!(stats.retained_receipts, 0);
    assert_eq!(receipts.len(), 4097);
    assert_eq!(opened, 4097);
    drop(scope);
    first_guard.as_ref().unwrap().validate().unwrap();
    invalidate_source(&fixture.case_id.0, &source.source_id);
    assert!(first_guard.unwrap().validate().is_err());
}

#[test]
fn registered_range_verification_completes_with_one_cpu_permit() {
    if isolated_process::run_in_child(
        "registered_range_verification_completes_with_one_cpu_permit",
        &[],
    ) {
        return;
    }
    let root = source_kernel::resources::global_pool();
    let budget = root
        .bounded_scope(
            source_kernel::resources::Resources {
                cpu: 1,
                ..root.static_limits()
            },
            None,
        )
        .unwrap();
    let pool = budget.pool();
    let _scope = pool.enter();
    assert_eq!(source_kernel::resources::current_pool().limits().cpu, 1);
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("single-cpu-verification", &bytes, &[]);
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let mut request = demand(
        &source,
        bytes.len() as u64,
        &[(0, bytes.len() as u64)],
        "single-cpu",
    );
    request.deadline_unix_ms = Some(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            + 10_000,
    );
    let proof = verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: request,
            file_id: None,
        },
        &batch,
        "registered-source/1",
        Some(&hex::encode(Sha256::digest(&bytes))),
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(proof.receipt().bytes_verified, bytes.len() as u64);
    assert_eq!(pool.snapshot().0.cpu, 0);
    assert_eq!(pool.snapshot().1.cpu, 1);
}

#[test]
fn range_digest_cannot_issue_a_native_checksum_receipt() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let scope = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let mut demand = demand(
        &source,
        bytes.len() as u64,
        &[(0, 16384)],
        "native-checksum",
    );
    demand.verification = domain::structure::ReadVerification::NativeChecksum;
    let opens = AtomicUsize::new(0);
    let result = batch.verify(
        scope,
        VerificationRequest {
            demand: &demand,
            adapter_version: "raw/1",
            policy_version: "bytes/1",
            expected_sha256: None,
            fresh: false,
            selected_plan: None,
        },
        &AtomicBool::new(false),
        || {
            opens.fetch_add(1, Ordering::Relaxed);
            Ok(support::raw(&fixture.path("source")))
        },
    );
    match result {
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::Unsupported),
        Ok(_) => panic!("native verification needs a native verifier"),
    }
    assert_eq!(opens.load(Ordering::Relaxed), 0);
    assert_eq!(batch.stats().unwrap().verified_bytes, 0);
}

#[test]
fn consumers_share_one_actual_verification_within_the_same_owner_window() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let opens = AtomicUsize::new(0);
    let mut proofs = Vec::new();
    for consumer in ["preview", "catalog"] {
        let demand = demand(&source, bytes.len() as u64, &[(0, 16384)], consumer);
        let scope = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
        proofs.push(
            batch
                .verify(
                    scope,
                    VerificationRequest {
                        demand: &demand,
                        adapter_version: "raw/1",
                        policy_version: "bytes/1",
                        expected_sha256: None,
                        fresh: false,
                        selected_plan: None,
                    },
                    &AtomicBool::new(false),
                    || {
                        opens.fetch_add(1, Ordering::Relaxed);
                        Ok(support::raw(&fixture.path("source")))
                    },
                )
                .unwrap(),
        );
    }
    assert_eq!(opens.load(Ordering::Relaxed), 1);
    assert!(Arc::ptr_eq(&proofs[0], &proofs[1]));
    assert_eq!(batch.stats().unwrap().verified_bytes, 16384);
    assert_eq!(batch.stats().unwrap().reused_receipts, 1);
    assert_eq!(batch.stats().unwrap().source_scopes, 1);
}

#[test]
fn a_changed_parent_invalidates_its_descendants_and_preserves_an_unrelated_branch() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let parent = fixture.source("parent", &bytes, &[]);
    let child = fixture.source(
        "derived-range",
        &bytes[0..4096],
        std::slice::from_ref(&parent),
    );
    let other = fixture.source("unrelated", &bytes, &[]);
    let child_scope = SourceReadScope::acquire(fixture.root.path(), &child).unwrap();
    let other_scope = SourceReadScope::acquire(fixture.root.path(), &other).unwrap();
    fixture.revise(&parent);
    assert!(child_scope.validate_cached().is_err());
    other_scope.validate_cached().unwrap();
}

#[test]
fn borrowed_reader_survives_owner_eviction_and_rejects_source_or_case_invalidation() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let first = fixture.source("first", &bytes, &[]);
    let second = fixture.source("second", &bytes, &[]);
    let scope = SourceReadScope::acquire(fixture.root.path(), &first).unwrap();
    let mut reader = scope.wrap(support::raw(&fixture.path("first"))).unwrap();
    drop(scope);
    let mut output = [0; 16];
    reader.read_exact(&mut output).unwrap();
    assert_eq!(output, bytes[..16]);
    invalidate_source(&fixture.case_id.0, "first");
    assert!(reader.read(&mut output).is_err());
    let scope = SourceReadScope::acquire(fixture.root.path(), &second).unwrap();
    scope.validate_full().unwrap();
    invalidate_case(&fixture.case_id.0);
    assert!(scope.validate_cached().is_err());
}

#[test]
fn same_content_generation_replacement_keeps_old_readers_and_other_sources() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let first = fixture.source("first", &bytes, &[]);
    let second = fixture.source("second", &bytes, &[]);
    let old = SourceReadScope::acquire(fixture.root.path(), &first).unwrap();
    let other = SourceReadScope::acquire(fixture.root.path(), &second).unwrap();
    let fingerprint = old.fingerprint().to_owned();
    let generation = old.generation_identity().to_owned();
    let control = persistence_source::control::open_source_db(
        fixture.root.path(),
        &domain::DataSourceId("first".into()),
    )
    .unwrap();
    seal(
        &control,
        "first",
        "replacement",
        &hex::encode(Sha256::digest(b"new-generation")),
    );
    old.validate_cached().unwrap();
    assert_eq!(old.fingerprint(), fingerprint);
    assert_eq!(old.generation_identity(), generation);
    other.validate_cached().unwrap();
}

#[test]
fn changed_catalog_generation_rejects_old_readers_without_affecting_other_sources() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let first = fixture.source("first", &bytes, &[]);
    let second = fixture.source("second", &bytes, &[]);
    let old = SourceReadScope::acquire(fixture.root.path(), &first).unwrap();
    let other = SourceReadScope::acquire(fixture.root.path(), &second).unwrap();
    let control = persistence_source::control::open_source_db(
        fixture.root.path(),
        &domain::DataSourceId("first".into()),
    )
    .unwrap();
    successor::publish(&control, |store| {
        store
            .write_envelope(
                persistence_source::test_fixtures::KeyspaceName::CatalogRecords,
                b"changed-catalog".to_vec(),
                &persistence_source::test_fixtures::VersionedEnvelope::new(
                    "catalog_record",
                    1,
                    "changed",
                    "first",
                    1,
                    b"actual changed directory content".to_vec(),
                ),
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
    });
    assert!(old.validate_cached().is_err());
    other.validate_cached().unwrap();
}

#[test]
fn grouped_publication_retains_each_verification_window_failure_after_receipts_are_released() {
    for failed_window in 0..2 {
        let fixture = Fixture::new();
        let bytes = bytes();
        let source = fixture.source("source", &bytes, &[]);
        let old = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
        let stale_reader = old.wrap(support::raw(&fixture.path("source"))).unwrap();
        let control = persistence_source::control::open_source_db(
            fixture.root.path(),
            &domain::DataSourceId("source".into()),
        )
        .unwrap();
        successor::publish(&control, |store| {
            store
                .write_envelope(
                    persistence_source::test_fixtures::KeyspaceName::CatalogRecords,
                    b"changed-catalog".to_vec(),
                    &persistence_source::test_fixtures::VersionedEnvelope::new(
                        "catalog_record",
                        1,
                        "changed",
                        "source",
                        1,
                        b"new catalog entry".to_vec(),
                    ),
                    persistence_source::store::PersistMode::SyncAll,
                )
                .unwrap();
        });
        assert!(old.validate_cached().is_err());
        let scope = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
        let demand = demand(
            &source,
            bytes.len() as u64,
            &[(0, bytes.len() as u64)],
            "publication",
        );
        let windows = [
            VerificationBatch::new(Some(attempt())).unwrap(),
            VerificationBatch::new(Some(attempt())).unwrap(),
        ];
        let request = |fresh| VerificationRequest {
            demand: &demand,
            adapter_version: "raw/1",
            policy_version: "publication/1",
            expected_sha256: None,
            fresh,
            selected_plan: None,
        };
        let receipts = windows
            .iter()
            .map(|window| {
                window
                    .verify(
                        scope.clone(),
                        request(false),
                        &AtomicBool::new(false),
                        || Ok(support::raw(&fixture.path("source"))),
                    )
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let guards = receipts
            .iter()
            .map(|receipt| receipt.publication_guard())
            .collect::<Vec<_>>();
        drop(receipts);
        let mut writer =
            CaseWriteSession::open_existing(&fixture.root.path().join("app.db")).unwrap();
        let result: Result<(), Box<dyn std::error::Error>> =
            source_kernel::source_runtime::SourcePublicationFence::with_case_guards(
                &mut writer,
                guards.clone(),
                |writer| {
                    writer.with_deferred_tx(|transaction| {
                        let mut metadata = CaseRepo::new(transaction)
                            .find_by_id(&fixture.case_id)?
                            .unwrap();
                        metadata.name = "guarded publication".into();
                        CaseRepo::new(transaction).update(&metadata)?;
                        assert!(windows[failed_window]
                            .verify(
                                scope.clone(),
                                request(true),
                                &AtomicBool::new(false),
                                || Ok(stale_reader),
                            )
                            .is_err());
                        scope.validate_cached().unwrap();
                        assert!(guards[failed_window].validate().is_err());
                        guards[1 - failed_window].validate().unwrap();
                        Ok(())
                    })
                },
            );
        assert!(result.is_err());
        assert!(writer.is_autocommit());
        let observer = persistence_sqlite::CaseWriteSession::open_existing(
            &fixture.root.path().join("app.db"),
        )
        .unwrap();
        let name = CaseRepo::new(&observer)
            .find_by_id(&fixture.case_id)
            .unwrap()
            .unwrap()
            .name;
        assert_ne!(name, "guarded publication");
        let mut metadata = CaseRepo::new(&observer)
            .find_by_id(&fixture.case_id)
            .unwrap()
            .unwrap();
        metadata.name = "independent commit".into();
        CaseRepo::new(&observer).update(&metadata).unwrap();
    }
}

#[test]
fn explicit_deep_verification_reads_again_and_invalidates_a_failed_branch() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let unrelated = fixture.source("unrelated", &bytes, &[]);
    let other = SourceReadScope::acquire(fixture.root.path(), &unrelated).unwrap();
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let demand = demand(
        &source,
        bytes.len() as u64,
        &[(0, 16384)],
        "deep-verification",
    );
    let expected = hex::encode(Sha256::digest(&bytes));
    let proof = verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand.clone(),
            file_id: None,
        },
        &batch,
        "raw/1",
        Some(&expected),
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    let path = fixture.path("source");
    let original_modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, vec![42; bytes.len()]).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(original_modified))
        .unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        original_modified
    );
    assert!(verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand,
            file_id: None
        },
        &batch,
        "raw/1",
        Some(&expected),
        true,
        &AtomicBool::new(false)
    )
    .is_err());
    assert!(proof.validate().is_err());
    other.validate_cached().unwrap();
}

#[test]
fn cached_receipt_cannot_be_committed_by_a_superseded_publication_owner() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let proof = verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand(&source, bytes.len() as u64, &[(0, 16384)], "publisher"),
            file_id: None,
        },
        &batch,
        "raw/1",
        None,
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    let factory = evidence_access::source_runtime::open_factory(
        &fixture.path("source"),
        &domain::DataSourceKind::Raw,
    )
    .unwrap();
    let old = SourcePublicationLease::acquire(&fixture.case_id.0, "source", factory.clone())
        .with_receipt(proof)
        .unwrap();
    let newer = SourcePublicationLease::acquire(&fixture.case_id.0, "source", factory);
    let mut output = CaseWriteSession::open_in_memory().unwrap();
    output.run_migrations().unwrap();
    let published = domain::CaseMeta {
        id: domain::CaseId("publication-output".into()),
        name: "publication".into(),
        number: None,
        examiner: None,
        notes: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    let result: persistence_sqlite::DbResult<_> =
        old.with_case_fence(&mut output, |owner| CaseRepo::new(owner).create(&published));
    assert!(result.is_err());
    drop(newer);
    assert!(old.validate().is_err());
    assert_eq!(CaseRepo::new(&output).list_all().unwrap().len(), 0);
}

#[test]
fn cancellation_and_deadline_expiry_cannot_return_a_cached_success() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let demand = demand(&source, bytes.len() as u64, &[(0, 16384)], "reader");
    verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand.clone(),
            file_id: None,
        },
        &batch,
        "raw/1",
        None,
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand.clone(),
            file_id: None
        },
        &batch,
        "raw/1",
        None,
        false,
        &AtomicBool::new(true)
    )
    .is_err());
    let mut expired = demand;
    expired.deadline_unix_ms = Some(1);
    assert!(verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: expired,
            file_id: None
        },
        &batch,
        "raw/1",
        None,
        false,
        &AtomicBool::new(false)
    )
    .is_err());
}

#[test]
fn simultaneous_consumers_reuse_one_range_receipt_and_policy_changes_require_new_reads() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let scope = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
    let batch = Arc::new(VerificationBatch::new(Some(attempt())).unwrap());
    let opens = Arc::new(AtomicUsize::new(0));
    let start = Arc::new(std::sync::Barrier::new(3));
    let mut tasks = Vec::new();
    for consumer in ["preview", "catalog"] {
        let scope = scope.clone();
        let batch = batch.clone();
        let opens = opens.clone();
        let start = start.clone();
        let path = fixture.path("source");
        let demand = demand(&source, bytes.len() as u64, &[(0, 16384)], consumer);
        tasks.push(std::thread::spawn(move || {
            start.wait();
            batch
                .verify(
                    scope,
                    VerificationRequest {
                        demand: &demand,
                        adapter_version: "raw/1",
                        policy_version: "range/1",
                        expected_sha256: None,
                        fresh: false,
                        selected_plan: None,
                    },
                    &AtomicBool::new(false),
                    || {
                        opens.fetch_add(1, Ordering::AcqRel);
                        Ok(support::raw(&path))
                    },
                )
                .unwrap()
        }));
    }
    start.wait();
    let receipts = tasks
        .into_iter()
        .map(|task| task.join().unwrap())
        .collect::<Vec<_>>();
    assert!(Arc::ptr_eq(&receipts[0], &receipts[1]));
    let demand = demand(&source, bytes.len() as u64, &[(0, 16384)], "preview");
    batch
        .verify(
            scope,
            VerificationRequest {
                demand: &demand,
                adapter_version: "raw/2",
                policy_version: "range/1",
                expected_sha256: None,
                fresh: false,
                selected_plan: None,
            },
            &AtomicBool::new(false),
            || {
                opens.fetch_add(1, Ordering::AcqRel);
                Ok(support::raw(&fixture.path("source")))
            },
        )
        .unwrap();
    assert_eq!(opens.load(Ordering::Acquire), 2);
}

#[test]
fn concurrent_same_content_generation_replacement_keeps_borrowed_reader_active() {
    let fixture = Fixture::new();
    let source = fixture.source("source", &bytes(), &[]);
    let scope = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
    let mut reader = scope.wrap(support::raw(&fixture.path("source"))).unwrap();
    let ready = Arc::new(std::sync::Barrier::new(2));
    let replaced = Arc::new(std::sync::Barrier::new(2));
    let reader_ready = ready.clone();
    let reader_replaced = replaced.clone();
    let task = std::thread::spawn(move || {
        reader.read_exact(&mut [0; 16]).unwrap();
        reader_ready.wait();
        reader_replaced.wait();
        reader.read_exact(&mut [0; 16]).unwrap();
    });
    ready.wait();
    let control = persistence_source::control::open_source_db(
        fixture.root.path(),
        &domain::DataSourceId(source.source_id),
    )
    .unwrap();
    seal(
        &control,
        "source",
        "replacement",
        &hex::encode(Sha256::digest(b"replacement")),
    );
    replaced.wait();
    task.join().unwrap();
}

#[test]
fn verified_physical_inputs_remain_readable_without_a_filesystem_catalog() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("physical", &bytes, &[]);
    persistence_sqlite::repositories::DataSourceRepo::new(&fixture.conn)
        .update_import_state(&domain::DataSourceId("physical".into()), "pending", None)
        .unwrap();
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &fixture.conn,
        fixture.root.path(),
        &source,
    )
    .unwrap();
    let binding = source_kernel::source_runtime::binding_for_scope(&scope);
    let batch = VerificationBatch::new(Some(attempt())).unwrap();
    let proof = verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand(
                &source,
                bytes.len() as u64,
                &[(0, 16384)],
                "physical-inspection",
            ),
            file_id: None,
        },
        &batch,
        "raw/1",
        Some(&hex::encode(Sha256::digest(&bytes))),
        true,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(proof.receipt().bytes_verified, bytes.len() as u64);
    assert_eq!(
        proof.receipt().generation_identity,
        binding.generation_identity()
    );
    assert_eq!(
        proof.receipt().scope_fingerprint,
        binding.scope_fingerprint()
    );
    assert_eq!(proof.receipt().source_revision, binding.capture().source);
    assert_eq!(proof.receipt().dependency_revisions, binding.dependencies());
}

#[test]
fn borrowed_e01_reader_survives_metadata_cache_eviction_and_releases_its_owner_later() {
    let fixture = Fixture::new();
    let (source, bytes, path) = fixture.e01_source("e01");
    let factory = evidence_access::source_runtime::open_factory_for_case(
        &path,
        &domain::DataSourceKind::E01,
        &AtomicBool::new(false),
        &fixture.case_id.0,
    )
    .unwrap();
    let runtime = evidence_access::source_runtime::SourceRuntime::new(
        evidence_access::source_runtime::SourceIdentity {
            case_id: fixture.case_id.0.clone(),
            data_source_id: domain::DataSourceId(source.source_id),
            revision: source.revision,
            source_kind: domain::DataSourceKind::E01,
            path,
        },
        factory.clone(),
    );
    let mut reader = runtime.open_reader().unwrap();
    image_access::e01_reader_cache::evict_e01_plans_for_case(&fixture.case_id.0);
    drop(runtime);
    drop(factory);
    let mut actual = vec![0; bytes.len()];
    reader.read_exact(&mut actual).unwrap();
    assert_eq!(actual, bytes);
    invalidate_case(&fixture.case_id.0);
    assert!(reader.seek(SeekFrom::Start(0)).is_err());
    image_access::e01_reader_cache::clear_e01_reader_cache_for_case(&fixture.case_id.0);
}

#[test]
fn an_exhausted_range_view_still_checks_invalidation_on_empty_reads_and_eof_seeks() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("source", &bytes, &[]);
    let cancel = AtomicBool::new(false);
    let plan = plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand(&source, bytes.len() as u64, &[(0, 16)], "preview"),
            file_id: None,
        },
        &cancel,
    )
    .unwrap();
    let mut reader = open_verified_view(plan, &cancel).unwrap();
    reader.read_exact(&mut [0; 16]).unwrap();
    invalidate_source(&fixture.case_id.0, "source");
    assert!(reader.read(&mut []).is_err());
    assert!(reader.seek(SeekFrom::End(0)).is_err());
}

#[test]
fn one_deep_window_verifies_shared_physical_dependencies_once_for_multiple_targets() {
    let fixture = Fixture::new();
    let array = registered_md::array(&fixture);
    let dependencies = persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.conn)
        .dependency_revisions(&array.source)
        .unwrap();
    assert_eq!(dependencies.len(), 3);
    assert!(array
        .parents
        .iter()
        .all(|parent| dependencies.contains(parent)));
    let batch = VerificationBatch::new_deep(Some(attempt())).unwrap();
    for offset in [0, 4096] {
        let content = &array.oracle[offset..offset + 4096];
        let request = RegisteredAccessRequest {
            demand: demand(
                &array.source,
                array.size,
                &[(offset as u64, content.len() as u64)],
                "deep",
            ),
            file_id: None,
        };
        let proof = verify_registered_access(
            &fixture.conn,
            fixture.root.path(),
            request,
            &batch,
            "registered-source/1",
            Some(&hex::encode(Sha256::digest(content))),
            false,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(proof.receipt().bytes_verified, 4096);
        assert_eq!(
            proof.receipt().output_sha256,
            hex::encode(Sha256::digest(content))
        );
        assert!(array
            .parents
            .iter()
            .all(|parent| proof.receipt().dependency_revisions.contains(parent)));
    }
    assert_eq!(
        batch.stats().unwrap().verified_bytes,
        array.physical_bytes + 8192
    );
    assert_eq!(batch.stats().unwrap().reused_receipts, 2);
}

#[test]
fn registered_receipt_identity_is_canonical_and_retains_owner_and_attempt_boundaries() {
    use domain::structure::{
        canonical_identity_digest, ByteRangeSet, ReadVerification, StructureAttemptRef,
    };
    #[derive(Serialize)]
    struct ReceiptIdentity<'a> {
        scope: &'a str,
        generation: &'a str,
        target: &'a str,
        ranges: &'a ByteRangeSet,
        adapter: &'a str,
        policy: &'a str,
        verification: ReadVerification,
        expected: Option<&'a str>,
        attempt: &'a StructureAttemptRef,
    }
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("canonical-receipt", &bytes, &[]);
    let expected = hex::encode(Sha256::digest(&bytes));
    let windows = [
        attempt(),
        attempt(),
        StructureAttemptRef {
            attempt_id: "another-attempt".into(),
            ..attempt()
        },
        StructureAttemptRef {
            owner: "another-owner".into(),
            ..attempt()
        },
    ];
    let mut ids = Vec::new();
    for window in windows {
        let batch = VerificationBatch::new(Some(window.clone())).unwrap();
        let requested = demand(
            &source,
            bytes.len() as u64,
            &[(0, bytes.len() as u64)],
            "canonical-receipt",
        )
        .with_attempt(window)
        .unwrap();
        let proof = verify_registered_access(
            &fixture.conn,
            fixture.root.path(),
            RegisteredAccessRequest {
                demand: requested,
                file_id: None,
            },
            &batch,
            "registered-source/1",
            Some(&expected),
            false,
            &AtomicBool::new(false),
        )
        .unwrap();
        let receipt = proof.receipt();
        let identity = ReceiptIdentity {
            scope: &receipt.scope_fingerprint,
            generation: &receipt.generation_identity,
            target: &receipt.target_fingerprint,
            ranges: &receipt.ranges,
            adapter: &receipt.adapter_version,
            policy: &receipt.policy_version,
            verification: receipt.verification,
            expected: receipt.expected_sha256.as_deref(),
            attempt: &receipt.attempt,
        };
        assert_eq!(
            receipt.id,
            canonical_identity_digest("registered-verification-receipt-v1", &identity).unwrap()
        );
        assert_eq!(receipt.id.len(), 64);
        assert!(receipt
            .id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));
        assert_eq!(receipt.output_sha256, expected);
        ids.push(receipt.id.clone());
    }
    assert_eq!(ids[0], ids[1]);
    assert_ne!(ids[0], ids[2]);
    assert_ne!(ids[0], ids[3]);
}

#[test]
fn canonical_digest_preserves_exact_u64_ranges_and_domain_boundaries() {
    use domain::structure::{
        canonical_blake3, canonical_identity, canonical_identity_digest, ByteRangeSet,
        CanonicalIdentityError,
    };
    #[derive(Serialize)]
    struct IntegerIdentity {
        revision: u64,
        ranges: ByteRangeSet,
    }
    let mut value = IntegerIdentity {
        revision: 9_007_199_254_740_992,
        ranges: ByteRangeSet::full(u64::MAX).unwrap(),
    };
    let first_id = canonical_blake3("exact-range-v1", &value).unwrap();
    assert_eq!(
        canonical_identity("exact-range-v1", &value).unwrap(),
        format!("exact-range-v1-{first_id}")
    );
    let first = canonical_identity_digest("exact-range-v1", &value).unwrap();
    assert_ne!(first, first_id);
    value.revision += 1;
    let next = canonical_identity_digest("exact-range-v1", &value).unwrap();
    assert_ne!(first, next);
    assert_eq!(
        canonical_identity_digest("exact-range-v1", &value).unwrap(),
        next
    );
    value.revision = u64::MAX;
    let maximum = canonical_identity_digest("exact-range-v1", &value).unwrap();
    assert_ne!(maximum, next);
    value.ranges = ByteRangeSet::full(u64::MAX - 1).unwrap();
    let smaller = canonical_identity_digest("exact-range-v1", &value).unwrap();
    assert_ne!(maximum, smaller);
    assert_ne!(
        smaller,
        canonical_identity_digest("exact-range-v2", &value).unwrap()
    );
    assert!(matches!(
        canonical_identity_digest("", &value),
        Err(CanonicalIdentityError::EmptyDomain)
    ));
    assert!(matches!(
        canonical_identity_digest("exact-range-v1", &1.0f64),
        Err(CanonicalIdentityError::FloatingPoint)
    ));
}

#[test]
fn scope_fingerprint_is_stable_and_binds_the_registered_source_path() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("scope-path", &bytes, &[]);
    let original = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
    let repeated = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
    assert_eq!(original.fingerprint(), repeated.fingerprint());
    assert_eq!(original.fingerprint().len(), 64);
    let replacement_path = fixture.root.path().join("relocated.raw");
    std::fs::write(&replacement_path, &bytes).unwrap();
    DataSourceRepo::new(&fixture.conn)
        .replace_source_path(
            &fixture.case_id,
            &domain::DataSourceId(source.source_id.clone()),
            &replacement_path,
        )
        .unwrap();
    let relocated = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
    assert_ne!(original.fingerprint(), relocated.fingerprint());
    assert!(original.validate_cached().is_err());
    assert!(repeated.validate_cached().is_err());
    relocated.validate_cached().unwrap();
}

#[test]
fn physical_scope_fingerprint_is_stable_and_rejects_changed_backing_bytes() {
    let fixture = Fixture::new();
    let content = bytes();
    let source = fixture.source("physical-scope-identity", &content, &[]);
    let acquire = || {
        SourceReadScope::acquire(fixture.root.path(), &source)
            .unwrap()
            .with_backing_files(&[fixture.path("physical-scope-identity")])
            .unwrap()
    };
    let first = acquire();
    let second = acquire();
    assert_eq!(first.fingerprint().len(), 64);
    assert_eq!(first.fingerprint(), second.fingerprint());
    first.validate_cached().unwrap();
    second.validate_cached().unwrap();
    replace_raw_bytes(&fixture.path("physical-scope-identity"));
    assert!(first.validate_cached().is_err());
    assert!(second.validate_cached().is_err());
}

#[test]
fn worker_read_scopes_preserve_identity_and_share_source_revocation() {
    let fixture = Fixture::new();
    let source = fixture.source("worker-read-scope", &bytes(), &[]);
    let original = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
    let worker = original.fork().unwrap();
    assert_eq!(worker.source(), original.source());
    assert_eq!(worker.fingerprint(), original.fingerprint());
    assert_eq!(worker.generation_identity(), original.generation_identity());
    original.validate_cached().unwrap();
    worker.validate_cached().unwrap();
    invalidate_source(&source.case_id, &source.source_id);
    assert!(original.validate_cached().is_err());
    assert!(worker.validate_cached().is_err());
    assert!(original.fork().is_err());
}

#[test]
fn partition_windows_preserve_registered_source_scope_invalidation() {
    for registration_change in [false, true] {
        let fixture = Fixture::new();
        let content = bytes();
        let source = fixture.source("partition-read-scope", &content, &[]);
        let scope = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
        let reader = scope
            .wrap(support::raw(&fixture.path("partition-read-scope")))
            .unwrap();
        let mut window = evidence_core::PartitionWindowReader::new(reader, 37, Some(1031)).unwrap();
        window.validate_read_scope().unwrap();
        let mut output = [0; 13];
        window.read_exact(&mut output).unwrap();
        assert_eq!(output, content[37..50]);

        if registration_change {
            fixture.revise(&source);
        } else {
            invalidate_source(&source.case_id, &source.source_id);
        }

        assert!(window.validate_read_scope().is_err());
        assert!(window.read(&mut output).is_err());
    }
}

#[test]
fn worker_read_scope_retains_physical_identity_and_detects_registration_changes() {
    for physical in [false, true] {
        let fixture = Fixture::new();
        let source = fixture.source("fork-registration", &bytes(), &[]);
        let original = SourceReadScope::acquire(fixture.root.path(), &source).unwrap();
        let original = if physical {
            original
                .with_backing_files(&[fixture.path("fork-registration")])
                .unwrap()
        } else {
            original
        };
        let worker = original.fork().unwrap();
        assert_eq!(worker.fingerprint(), original.fingerprint());
        if physical {
            replace_raw_bytes(&fixture.path("fork-registration"));
        } else {
            DataSourceRepo::new(&fixture.conn)
                .replace_source_path(
                    &fixture.case_id,
                    &domain::DataSourceId(source.source_id.clone()),
                    std::path::Path::new("changed.raw"),
                )
                .unwrap();
        }
        assert!(original.validate_cached().is_err());
        assert!(worker.validate_cached().is_err());
    }
}
