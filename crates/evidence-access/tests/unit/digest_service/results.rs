use super::*;
use domain::evidence_lineage::EvidenceRef;
use persistence_sqlite::{repositories::EvidenceDigestRepo, CaseReadSession};
use sha2::{Digest, Sha256};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[path = "results_fixture.rs"]
mod fixture;
use fixture::{Fixture, Successor, OLD_BYTES};

#[path = "results_child.rs"]
mod child;
#[path = "results_classification.rs"]
mod classification;
#[path = "file_binding.rs"]
mod file_binding;

fn request(fixture: &Fixture, file_ref: Option<EvidenceRef>) -> DigestResultsRequest {
    DigestResultsRequest {
        data_source_id: fixture.source.source_id.clone(),
        file_ref,
        partition_index: None,
    }
}

fn replace_on_query(
    reader: &mut CaseReadSession,
    successor: Successor,
    record: Option<persistence_sqlite::repositories::EvidenceDigestRecord>,
) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    persistence_sqlite::test_fixtures::on_next_evidence_digest_read(reader, move || {
        observed.fetch_add(1, Ordering::SeqCst);
        successor.publish(record.as_ref());
    })
    .unwrap();
    calls
}

#[test]
fn entry_scope_rejects_a_newer_digest() {
    assert_entry_scope_rejects(true);
}

#[test]
fn entry_scope_rejects_a_stale_old_digest() {
    assert_entry_scope_rejects(false);
}

fn assert_entry_scope_rejects(replace_digest: bool) {
    let fixture = Fixture::new();
    let original_ref = fixture.file_ref();
    let original_fingerprint = fixture.file_fingerprint();
    let original_value = hex::encode(Sha256::digest(OLD_BYTES));
    fixture.save(&fixture.record(true, "sha256", &original_fingerprint, &original_value));
    let successor = fixture.successor(true);
    assert_ne!(successor.fingerprint, original_fingerprint);
    assert_ne!(successor.value, original_value);
    let mut replacement = fixture.record(true, "sha256", &successor.fingerprint, &successor.value);
    replacement.byte_length = fixture::NEW_BYTES.len() as u64;
    let mut reader = fixture.reader();
    let calls = replace_on_query(
        &mut reader,
        successor.clone(),
        replace_digest.then(|| replacement.clone()),
    );
    let result = list(
        &reader,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(original_ref)),
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(
        matches!(result, Err(DigestServiceError::EvidenceChanged)),
        "{result:?}"
    );
    let stored = EvidenceDigestRepo::new(&reader)
        .list(
            &fixture.case.0,
            &fixture.source.source_id,
            Some(&fixture.global),
            None,
        )
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].source_revision,
        if replace_digest {
            &successor.fingerprint
        } else {
            &original_fingerprint
        }
        .as_str()
    );
    // A current reference still reports the retained G1 record as stale.
    let current = list(
        &reader,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(fixture.file_ref())),
    )
    .unwrap();
    assert_eq!(current.len(), 1);
    assert_eq!(current[0].stale, !replace_digest);
    fixture.save(&replacement);
    let current = list(
        &reader,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(fixture.file_ref())),
    )
    .unwrap();
    assert_eq!(current[0].digest.value, successor.value);
    assert_eq!(
        current[0].digest.byte_length,
        fixture::NEW_BYTES.len() as u64
    );
    assert_eq!(current[0].input_fingerprint, successor.fingerprint);
    assert!(!current[0].stale);
}

#[test]
fn return_guard_rejects_a_catalog_change_after_all_fingerprints_are_read() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let fingerprint = fixture.file_fingerprint();
    let value = hex::encode(Sha256::digest(OLD_BYTES));
    fixture.save(&fixture.record(true, "sha256", &fingerprint, &value));
    let successor = fixture.successor(true);
    let reader = fixture.reader();
    let pending = read_results(
        &reader,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(reference)),
    )
    .unwrap();
    assert_eq!(pending.results.len(), 1);
    assert_eq!(pending.results[0].input_fingerprint, fingerprint);
    assert!(!pending.results[0].stale);
    successor.publish(None);
    assert!(matches!(
        pending.finish(),
        Err(DigestServiceError::EvidenceChanged)
    ));
}

#[test]
fn empty_and_source_only_file_queries_keep_the_entry_scope() {
    for source_only in [false, true] {
        let fixture = Fixture::new();
        let reference = fixture.file_ref();
        if source_only {
            fixture.save(&fixture.record(
                false,
                "sha256",
                &fixture.source_fingerprint(),
                "source-digest",
            ));
        }
        let successor = fixture.successor(true);
        let mut reader = fixture.reader();
        let calls = replace_on_query(&mut reader, successor, None);
        let result = list(
            &reader,
            fixture.root.path(),
            &fixture.case,
            request(&fixture, Some(reference)),
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(matches!(result, Err(DigestServiceError::EvidenceChanged)));
    }
}

#[test]
fn empty_and_source_only_results_validate_the_scope_at_return() {
    for source_only in [false, true] {
        let fixture = Fixture::new();
        let reference = fixture.file_ref();
        let source_fingerprint = fixture.source_fingerprint();
        if source_only {
            fixture.save(&fixture.record(false, "sha256", &source_fingerprint, "source-digest"));
        }
        let successor = fixture.successor(true);
        let reader = fixture.reader();
        let pending = read_results(
            &reader,
            fixture.root.path(),
            &fixture.case,
            request(&fixture, Some(reference)),
        )
        .unwrap();
        assert_eq!(pending.results.len(), usize::from(source_only));
        if source_only {
            assert_eq!(pending.results[0].input_fingerprint, source_fingerprint);
            assert!(!pending.results[0].stale);
        }
        successor.publish(None);
        assert!(matches!(
            pending.finish(),
            Err(DigestServiceError::EvidenceChanged)
        ));
    }
}

#[test]
fn equivalent_catalog_successor_preserves_bound_fingerprints_and_all_algorithms() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let fingerprint = fixture.file_fingerprint();
    let source_fingerprint = fixture.source_fingerprint();
    for (algorithm, value) in [("md5", "file-md5"), ("sha256", "file-sha256")] {
        fixture.save(&fixture.record(true, algorithm, &fingerprint, value));
    }
    fixture.save(&fixture.record(false, "sha1", &source_fingerprint, "source-sha1"));
    let successor = fixture.successor(false);
    assert_eq!(successor.fingerprint, fingerprint);
    assert_ne!(successor.name, successor.parent);
    let mut reader = fixture.reader();
    let calls = replace_on_query(&mut reader, successor, None);
    let listed = list(
        &reader,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(reference)),
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(listed.len(), 3);
    for result in listed {
        assert_eq!(
            result.input_fingerprint,
            if result.digest.scope == DigestScope::File {
                &fingerprint
            } else {
                &source_fingerprint
            }
            .as_str()
        );
        assert!(!result.stale);
    }
}

#[test]
fn source_queries_without_file_refs_keep_stale_source_records() {
    let fixture = Fixture::new();
    persistence_sqlite::repositories::DataSourceRepo::new(&fixture.conn)
        .update_import_state(
            &domain::DataSourceId(fixture.source.source_id.clone()),
            "failed",
            None,
        )
        .unwrap();
    let source_fingerprint = fixture.source_fingerprint();
    fixture.save(&fixture.record(
        false,
        "sha256",
        &source_fingerprint,
        "original-source-value",
    ));
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.conn);
    let (_, mut content) = revisions
        .current(&fixture.case.0, &fixture.source.source_id)
        .unwrap();
    content.acquisition_id = domain::structure::AcquisitionId("next-capture".into());
    revisions
        .bind(&fixture.case.0, &fixture.source.source_id, &content, true)
        .unwrap();
    let listed = list(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, None),
    )
    .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].input_fingerprint, source_fingerprint);
    assert_eq!(listed[0].digest.value, "original-source-value");
    assert!(listed[0].stale);
}

#[test]
fn source_and_partition_share_one_fingerprint_and_validate_it_at_return() {
    let fixture = Fixture::new();
    let fingerprint = fixture.source_fingerprint();
    let mut partition = fixture.record(false, "sha256", &fingerprint, "partition-value");
    partition.scope = "Partition".into();
    partition.partition_index = Some(3);
    fixture.save(&partition);
    fixture.save(&fixture.record(false, "sha256", &fingerprint, "source-value"));

    let mut request = request(&fixture, None);
    request.partition_index = Some(3);
    let pending = read_results(&fixture.conn, fixture.root.path(), &fixture.case, request).unwrap();
    assert_eq!(pending.results.len(), 2);
    assert!(pending.results.iter().all(|record| !record.stale));

    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.conn);
    let (_, mut content) = revisions
        .current(&fixture.case.0, &fixture.source.source_id)
        .unwrap();
    content.acquisition_id = domain::structure::AcquisitionId("next-capture".into());
    revisions
        .bind(&fixture.case.0, &fixture.source.source_id, &content, true)
        .unwrap();
    assert!(matches!(
        pending.finish(),
        Err(DigestServiceError::EvidenceChanged)
    ));
}

#[test]
fn source_and_partition_reject_backing_rewrite_at_return() {
    let fixture = Fixture::new();
    let fingerprint = fixture.source_fingerprint();
    let mut partition = fixture.record(false, "sha256", &fingerprint, "partition-value");
    partition.scope = "Partition".into();
    partition.partition_index = Some(3);
    fixture.save(&partition);
    fixture.save(&fixture.record(false, "sha256", &fingerprint, "source-value"));

    let mut request = request(&fixture, None);
    request.partition_index = Some(3);
    let pending = read_results(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case,
        request.clone(),
    )
    .unwrap();
    assert_eq!(pending.results.len(), 2);
    assert!(pending.results.iter().all(|record| !record.stale));

    std::fs::write(
        fixture.root.path().join("evidence/old.txt"),
        fixture::NEW_BYTES,
    )
    .unwrap();
    let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.conn);
    assert_eq!(
        revisions
            .current(&fixture.case.0, &fixture.source.source_id)
            .unwrap()
            .0,
        fixture.source
    );
    assert_ne!(fixture.source_fingerprint(), fingerprint);
    assert!(matches!(
        pending.finish(),
        Err(DigestServiceError::EvidenceChanged)
    ));

    let refreshed = list(&fixture.conn, fixture.root.path(), &fixture.case, request).unwrap();
    assert_eq!(refreshed.len(), 2);
    assert!(refreshed.iter().all(|record| record.stale));
    assert!(refreshed
        .iter()
        .all(|record| record.input_fingerprint == fingerprint));
}

#[test]
fn return_guard_rejects_source_revision_changes_and_explicit_revocation() {
    for new_revision in [false, true] {
        let fixture = Fixture::new();
        let reference = fixture.file_ref();
        let fingerprint = fixture.file_fingerprint();
        fixture.save(&fixture.record(true, "sha256", &fingerprint, "original-digest"));
        let reader = fixture.reader();
        let pending = read_results(
            &reader,
            fixture.root.path(),
            &fixture.case,
            request(&fixture, Some(reference)),
        )
        .unwrap();
        assert_eq!(pending.results[0].input_fingerprint, fingerprint);
        assert!(!pending.results[0].stale);
        if new_revision {
            let writer = persistence_sqlite::CaseWriteSession::open_existing(
                &fixture.root.path().join("app.db"),
            )
            .unwrap();
            let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(&writer);
            let (_, mut content) = revisions
                .current(&fixture.case.0, &fixture.source.source_id)
                .unwrap();
            content.acquisition_id = domain::structure::AcquisitionId("replacement-capture".into());
            let replacement = revisions
                .bind(&fixture.case.0, &fixture.source.source_id, &content, true)
                .unwrap();
            assert_ne!(replacement, fixture.source);
        } else {
            source_kernel::source_runtime::invalidate_source(
                &fixture.case.0,
                &fixture.source.source_id,
            );
        }
        assert!(matches!(
            pending.finish(),
            Err(DigestServiceError::EvidenceChanged)
        ));
    }
}

#[test]
fn return_guard_rejects_a_deleted_source() {
    let fixture = Fixture::new();
    let reference = fixture.file_ref();
    let fingerprint = fixture.file_fingerprint();
    fixture.save(&fixture.record(true, "sha256", &fingerprint, "original-digest"));
    let reader = fixture.reader();
    let pending = read_results(
        &reader,
        fixture.root.path(),
        &fixture.case,
        request(&fixture, Some(reference)),
    )
    .unwrap();
    assert!(!pending.results[0].stale);
    let writer =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    let sources = persistence_sqlite::repositories::DataSourceRepo::new(&writer);
    let source = domain::DataSourceId(fixture.source.source_id.clone());
    sources
        .delete_cascade_with_audit(&source, "digest result scope retirement fixture")
        .unwrap();
    assert!(sources
        .find_by_id(&fixture.case, &source)
        .unwrap()
        .is_none());
    assert!(matches!(
        pending.finish(),
        Err(DigestServiceError::EvidenceChanged)
    ));
}

#[test]
fn scope_io_failures_preserve_the_typed_source_error() {
    let marker = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "fixture access error");
    match identity::scope_error(marker) {
        DigestServiceError::File(crate::file_service::FileServiceError::Io(error)) => {
            assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
            assert_eq!(error.to_string(), "fixture access error");
        }
        error => panic!("unexpected scope error: {error:?}"),
    }
    assert!(matches!(
        identity::scope_error(std::io::Error::other(
            source_kernel::source_runtime::SourceInvalidated
        )),
        DigestServiceError::EvidenceChanged,
    ));
}
