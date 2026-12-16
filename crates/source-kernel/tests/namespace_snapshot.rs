#[path = "support/namespace_snapshot.rs"]
mod fixture;
use source_kernel as kernel;

#[path = "namespace_snapshot/analysis_generation.rs"]
mod analysis_generation;

use std::{collections::BTreeSet, time::Duration};

use domain::structure::{NamespaceFilter, NamespaceOrdering};
use persistence_sqlite::repositories::DataSourceRepo;
use source_kernel::source_runtime::{
    FileNamespaceSnapshot, NamespaceSnapshotError, UnsupportedNamespaceFeature,
    MAX_NAMESPACE_PAGE_BYTES,
};

use fixture::{entry, query, Fixture};

const PAGE_BYTES: u64 = 1024 * 1024;

fn open(fixture: &Fixture, rows: u32) -> FileNamespaceSnapshot {
    FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        query(rows),
        None,
        PAGE_BYTES,
    )
    .unwrap()
}

// Exercises directory algorithms over actual Fjall catalogs and generation manifests.
#[test]
fn catalogs_of_1_512_4096_and_4097_nonempty_entries_have_complete_keyset_pages() {
    for (count, rows) in [(1, 512), (512, 512), (4096, 512), (4097, 512), (4097, 1)] {
        let fixture = Fixture::new(count);
        let mut namespace = open(&fixture, rows);
        let mut cursor = None;
        let mut ids = BTreeSet::new();
        let mut ordinal = 0;
        let mut pages = 0;
        loop {
            persistence_source::instrumentation::enable();
            persistence_source::instrumentation::reset();
            let page = namespace.page(cursor.as_deref()).unwrap();
            assert!(persistence_source::instrumentation::snapshot().scan_calls <= 8);
            assert_eq!(page.first_ordinal, ordinal);
            assert_eq!(page.snapshot_id, namespace.snapshot_id());
            assert_eq!(page.query_sha256, namespace.query_sha256());
            assert!(page.entries.len() <= rows as usize);
            assert!(serde_json::to_vec(&page).unwrap().len() as u64 <= PAGE_BYTES);
            assert_eq!(page.page_sha256.len(), 64);
            for entry in &page.entries {
                assert_eq!(entry.size, Some(64));
                assert_eq!(entry.data_source_id.0, fixture.source.source_id);
                assert!(ids.insert(entry.id.0.clone()));
            }
            ordinal += page.entries.len() as u64;
            pages += 1;
            cursor = page.next_cursor;
            if cursor.is_none() {
                assert_eq!(page.eof_witness.as_deref().map(str::len), Some(64));
                break;
            }
            assert!(page.eof_witness.is_none());
        }
        assert_eq!(ordinal, count as u64);
        assert_eq!(pages, count.div_ceil(rows as usize));
        assert_eq!(
            ids,
            (0..count)
                .map(|index| format!("entry-{index:06}"))
                .collect::<BTreeSet<_>>()
        );
    }
}

#[test]
fn first_and_continuation_page_replays_have_identical_contents_cursors_and_proofs() {
    let fixture = Fixture::new(40);
    let mut namespace = open(&fixture, 7);
    let first = namespace.page(None).unwrap();
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(namespace.page(None).unwrap()).unwrap(),
    );
    let token = first.next_cursor.as_deref().unwrap();
    let second = namespace.page(Some(token)).unwrap();
    assert_eq!(second.first_ordinal, 7);
    assert_ne!(first.page_sha256, second.page_sha256);
    assert_eq!(
        serde_json::to_value(&second).unwrap(),
        serde_json::to_value(namespace.page(Some(token)).unwrap()).unwrap(),
    );
}

#[test]
fn single_file_selection_uses_point_indexes_and_report_outlives_storage_ownership() {
    let fixture = Fixture::new(4097);
    let mut namespace = FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        query(512),
        Some("entry-004096"),
        PAGE_BYTES,
    )
    .unwrap();
    persistence_source::instrumentation::enable();
    persistence_source::instrumentation::reset();
    let page = namespace.page(None).unwrap();
    assert_eq!(
        persistence_source::instrumentation::snapshot().scan_entries,
        0
    );
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].id.0, "entry-004096");
    assert!(page.next_cursor.is_none());
    assert!(page.eof_witness.is_some());
    assert!(persistence_source::runtime::close_source_store(
        fixture.root.path(),
        &fixture.source.source_id,
    )
    .unwrap()
    .is_none());
    drop(namespace);
    let close = persistence_source::runtime::close_source_store(
        fixture.root.path(),
        &fixture.source.source_id,
    )
    .unwrap()
    .expect("page data retained a storage handle");
    let report = serde_json::to_string(&page).unwrap();
    assert!(!report.contains(fixture.root.path().to_str().unwrap()));
    assert_eq!(page.entries[0].size, Some(64));
    drop(close);
}

#[test]
fn file_kind_and_path_prefix_seek_the_native_index_without_scanning_unrelated_entries() {
    let mut entries = (0..2048)
        .map(|index| {
            let mut entry = entry(index, None, false);
            entry.path = format!("a-before/{}.dat", entry.id.0);
            entry
        })
        .collect::<Vec<_>>();
    for (index, path, directory) in [
        (2048, "focus/a.dat", false),
        (2049, "focus/b.dat", false),
        (2050, "focus/directory", true),
        (2051, "z-after/file.dat", false),
    ] {
        let mut record = entry(index, None, directory);
        record.path = path.into();
        entries.push(record);
    }
    let fixture = Fixture::with_entries(entries);
    let mut request = query(512);
    request.filters = BTreeSet::from([
        NamespaceFilter::EntryKind {
            native_kind: "file".into(),
        },
        NamespaceFilter::PathPrefix {
            value: "focus/".into(),
        },
    ]);
    let mut namespace = FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        request,
        None,
        PAGE_BYTES,
    )
    .unwrap();
    persistence_source::instrumentation::enable();
    persistence_source::instrumentation::reset();
    let page = namespace.page(None).unwrap();
    assert_eq!(
        page.entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        ["focus/a.dat", "focus/b.dat"]
    );
    assert!(page.next_cursor.is_none());
    assert!(page.eof_witness.is_some());
    assert!(persistence_source::instrumentation::snapshot().scan_entries <= 6);
}

#[test]
fn missing_prefix_and_empty_source_produce_verified_empty_eof_pages() {
    let fixture = Fixture::new(0);
    let mut namespace = open(&fixture, 512);
    let page = namespace.page(None).unwrap();
    assert!(page.entries.is_empty());
    assert_eq!(page.first_ordinal, 0);
    assert!(page.next_cursor.is_none());
    assert!(page.eof_witness.is_some());
    let mut request = query(2);
    request.filters = BTreeSet::from([
        NamespaceFilter::EntryKind {
            native_kind: "file".into(),
        },
        NamespaceFilter::PathPrefix {
            value: "missing/".into(),
        },
    ]);
    let fixture = Fixture::new(2);
    let mut namespace = FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        request,
        None,
        PAGE_BYTES,
    )
    .unwrap();
    assert!(namespace.page(None).unwrap().entries.is_empty());
}

#[test]
fn directory_parent_and_exact_path_queries_use_native_indexes() {
    let mut root = entry(0, None, true);
    root.path = "directory".into();
    let mut child = entry(1, Some(&root.id.0), false);
    child.path = "directory/file.dat".into();
    let mut directory = entry(2, Some(&root.id.0), true);
    directory.path = "directory/nested".into();
    let unrelated = entry(3, None, false);
    let fixture = Fixture::with_entries(vec![root, child, directory, unrelated]);
    let mut namespace = FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        query(1),
        Some("entry-000000"),
        PAGE_BYTES,
    )
    .unwrap();
    let first = namespace.page(None).unwrap();
    assert_eq!(first.entries.len(), 1);
    let second = namespace.page(first.next_cursor.as_deref()).unwrap();
    assert_eq!(second.entries.len(), 1);
    assert!(second.eof_witness.is_some());
    let ids = [
        first.entries[0].id.0.clone(),
        second.entries[0].id.0.clone(),
    ]
    .into_iter()
    .collect::<BTreeSet<_>>();
    assert_eq!(
        ids,
        BTreeSet::from(["entry-000001".into(), "entry-000002".into()])
    );
    assert_eq!(
        namespace.parent_of("entry-000001").unwrap().unwrap().id.0,
        "entry-000000"
    );
    assert!(namespace.parent_of("entry-000000").unwrap().is_none());
    assert_eq!(
        namespace
            .entry_by_path("directory/file.dat")
            .unwrap()
            .unwrap()
            .id
            .0,
        "entry-000001"
    );
    let mut directories = query(512);
    directories.filters.insert(NamespaceFilter::EntryKind {
        native_kind: "directory".into(),
    });
    let mut namespace = FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        directories,
        Some("entry-000000"),
        PAGE_BYTES,
    )
    .unwrap();
    let page = namespace.page(None).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].id.0, "entry-000002");
}

#[test]
fn unsupported_prefix_kind_and_ordering_queries_are_explicitly_rejected() {
    let fixture = Fixture::new(1);
    for (filter, expected) in [
        (
            NamespaceFilter::NamePrefix {
                value: "item".into(),
            },
            UnsupportedNamespaceFeature::NamePrefix,
        ),
        (
            NamespaceFilter::PathPrefix {
                value: "tree/".into(),
            },
            UnsupportedNamespaceFeature::PathPrefix,
        ),
        (
            NamespaceFilter::EntryKind {
                native_kind: "directory".into(),
            },
            UnsupportedNamespaceFeature::EntryKind,
        ),
    ] {
        let mut request = query(1);
        request.filters.insert(filter);
        assert!(matches!(
            FileNamespaceSnapshot::open(
                fixture.root.path(), fixture.source.clone(), request, None, PAGE_BYTES,
            ),
            Err(NamespaceSnapshotError::Unsupported(feature)) if feature == expected
        ));
    }
    let mut request = query(1);
    request.ordering = NamespaceOrdering::NameAscending;
    assert!(matches!(
        FileNamespaceSnapshot::open(
            fixture.root.path(),
            fixture.source.clone(),
            request,
            None,
            PAGE_BYTES,
        ),
        Err(NamespaceSnapshotError::Unsupported(
            UnsupportedNamespaceFeature::Ordering
        ))
    ));
}

#[test]
fn serialized_page_byte_budget_reduces_rows_without_omitting_entries() {
    let fixture = Fixture::new(19);
    let mut namespace = FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        query(512),
        None,
        1800,
    )
    .unwrap();
    let mut cursor = None;
    let mut ids = BTreeSet::new();
    loop {
        let page = namespace.page(cursor.as_deref()).unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= 1800);
        assert!(!page.entries.is_empty());
        assert!(page.entries.len() < 19);
        assert_eq!(page.first_ordinal, ids.len() as u64);
        for entry in page.entries {
            assert!(ids.insert(entry.id.0));
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            assert!(page.eof_witness.is_some());
            break;
        }
    }
    assert_eq!(ids.len(), 19);
}

#[test]
fn oversized_records_and_invalid_page_limits_fail_explicitly() {
    let mut record = entry(0, None, false);
    record.path = "x".repeat(4096);
    let fixture = Fixture::with_entries(vec![record]);
    let mut namespace = FileNamespaceSnapshot::open(
        fixture.root.path(),
        fixture.source.clone(),
        query(512),
        None,
        1800,
    )
    .unwrap();
    assert!(matches!(
        namespace.page(None),
        Err(NamespaceSnapshotError::PageBytes { .. })
    ));
    assert!(matches!(
        FileNamespaceSnapshot::open(
            fixture.root.path(),
            fixture.source.clone(),
            query(513),
            None,
            PAGE_BYTES,
        ),
        Err(NamespaceSnapshotError::PageRows {
            requested: 513,
            limit: 512
        })
    ));
    assert!(matches!(
        FileNamespaceSnapshot::open(
            fixture.root.path(),
            fixture.source.clone(),
            query(1),
            None,
            MAX_NAMESPACE_PAGE_BYTES + 1,
        ),
        Err(NamespaceSnapshotError::PageBytes { .. })
    ));
}

#[test]
fn forged_foreign_and_query_mismatched_cursors_are_rejected() {
    let fixture = Fixture::new(3);
    let mut first = open(&fixture, 1);
    let token = first.page(None).unwrap().next_cursor.unwrap();
    assert!(matches!(
        first.page(Some("invented")),
        Err(NamespaceSnapshotError::UnknownCursor)
    ));
    let mut altered = token.clone();
    altered.push('0');
    assert!(matches!(
        first.page(Some(&altered)),
        Err(NamespaceSnapshotError::UnknownCursor)
    ));
    let mut same_query = open(&fixture, 1);
    assert!(matches!(
        same_query.page(Some(&token)),
        Err(NamespaceSnapshotError::UnknownCursor)
    ));
    let mut different_query = open(&fixture, 2);
    assert!(matches!(
        different_query.page(Some(&token)),
        Err(NamespaceSnapshotError::UnknownCursor)
    ));
    let other_fixture = Fixture::new(3);
    let mut other = open(&other_fixture, 1);
    assert!(matches!(
        other.page(Some(&token)),
        Err(NamespaceSnapshotError::UnknownCursor)
    ));
}

#[test]
fn expired_and_evicted_cursors_are_rejected_without_limiting_total_enumeration() {
    let fixture = Fixture::new(300);
    let mut namespace = open(&fixture, 1);
    let oldest = namespace.page(None).unwrap().next_cursor.unwrap();
    let mut cursor = Some(oldest.clone());
    let mut count = 1;
    while let Some(token) = cursor {
        let page = namespace.page(Some(&token)).unwrap();
        count += page.entries.len();
        cursor = page.next_cursor;
    }
    assert_eq!(count, 300);
    assert!(matches!(
        namespace.page(Some(&oldest)),
        Err(NamespaceSnapshotError::UnknownCursor)
    ));
    let mut expiring = FileNamespaceSnapshot::open_with_cursor_ttl(
        fixture.root.path(),
        fixture.source.clone(),
        query(1),
        None,
        PAGE_BYTES,
        Duration::from_secs(1),
    )
    .unwrap();
    let token = expiring.page(None).unwrap().next_cursor.unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    assert!(matches!(
        expiring.page(Some(&token)),
        Err(NamespaceSnapshotError::CursorExpired)
    ));
}

#[test]
fn source_revision_replacement_and_deletion_revoke_existing_pages() {
    let fixture = Fixture::new(3);
    let mut namespace = open(&fixture, 1);
    let cursor = namespace.page(None).unwrap().next_cursor.unwrap();
    let replacement = fixture.replace_revision();
    assert_ne!(replacement, fixture.source);
    assert!(matches!(
        namespace.page(Some(&cursor)),
        Err(NamespaceSnapshotError::SourceInvalidated)
    ));
    let fixture = Fixture::new(3);
    let mut namespace = open(&fixture, 1);
    let cursor = namespace.page(None).unwrap().next_cursor.unwrap();
    DataSourceRepo::new(&fixture.case)
        .delete_cascade_with_audit(
            &domain::DataSourceId(fixture.source.source_id.clone()),
            "{}",
        )
        .unwrap();
    assert!(matches!(
        namespace.page(Some(&cursor)),
        Err(NamespaceSnapshotError::SourceInvalidated)
    ));
}

#[test]
fn catalog_or_manifest_changes_reject_pages_bound_to_the_original_snapshot() {
    let fixture = Fixture::new(3);
    let mut namespace = open(&fixture, 1);
    let cursor = namespace.page(None).unwrap().next_cursor.unwrap();
    let control = fixture.control();
    let mut added = entry(3, None, false);
    added.data_source_id = domain::DataSourceId(fixture.source.source_id.clone());
    fixture::successor::replace_file(&control, &added);
    assert!(matches!(
        namespace.page(Some(&cursor)),
        Err(NamespaceSnapshotError::SourceInvalidated)
    ));
    drop(namespace);
    let mut namespace = open(&fixture, 1);
    let cursor = namespace.page(None).unwrap().next_cursor.unwrap();
    fixture::seal(
        &control,
        &fixture.source.source_id,
        "catalog-another-attempt",
    );
    assert!(matches!(
        namespace.page(Some(&cursor)),
        Err(NamespaceSnapshotError::SourceInvalidated)
    ));
}

#[test]
fn persisted_checkpoint_resumes_after_the_original_snapshot_is_released() {
    let fixture = Fixture::new(1200);
    let mut original = open(&fixture, 512);
    let first = original.page(None).unwrap();
    let checkpoint = original.checkpoint(&fixture.control(), &first).unwrap();
    let native = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &fixture.source.source_id,
    )
    .unwrap();
    let address = artifact_storage::ObjectAddress::parse(&checkpoint.receipt_sha256).unwrap();
    let receipt: serde_json::Value =
        serde_json::from_slice(&native.artifacts().read(&address).unwrap()).unwrap();
    assert!(receipt["expiresUnixMs"].is_null());
    drop(native);
    assert_eq!(checkpoint.next_ordinal, 512);
    assert_eq!(checkpoint.last_page_sha256, first.page_sha256);
    let second = original.page(first.next_cursor.as_deref()).unwrap();
    drop(original);
    let serialized = serde_json::to_vec(&checkpoint).unwrap();
    let checkpoint = serde_json::from_slice(&serialized).unwrap();
    let mut restored = FileNamespaceSnapshot::resume_from_checkpoint(
        fixture.root.path(),
        fixture.source.clone(),
        query(512),
        None,
        PAGE_BYTES,
        &checkpoint,
    )
    .unwrap();
    let resumed = restored.page(None).unwrap();
    assert_eq!(
        serde_json::to_value(&resumed).unwrap(),
        serde_json::to_value(&second).unwrap()
    );
    let next_checkpoint = restored.checkpoint(&fixture.control(), &resumed).unwrap();
    assert_eq!(next_checkpoint.next_ordinal, 1024);
    let final_page = restored.page(resumed.next_cursor.as_deref()).unwrap();
    assert_eq!(final_page.first_ordinal, 1024);
    assert_eq!(final_page.entries.len(), 176);
    assert!(final_page.eof_witness.is_some());
    assert!(matches!(
        restored.checkpoint(&fixture.control(), &final_page),
        Err(NamespaceSnapshotError::CompleteCheckpoint)
    ));
}

#[test]
fn checkpoint_receipt_rejects_changed_ordinals_hashes_cursors_and_unissued_pages() {
    let fixture = Fixture::new(4);
    let mut original = open(&fixture, 1);
    let page = original.page(None).unwrap();
    let saved = original.checkpoint(&fixture.control(), &page).unwrap();
    let mut forged_page = page.clone();
    forged_page.first_ordinal = 90;
    assert!(matches!(
        original.checkpoint(&fixture.control(), &forged_page),
        Err(NamespaceSnapshotError::InvalidCheckpoint)
    ));
    for index in 0..3 {
        let mut checkpoint = saved.clone();
        match index {
            0 => checkpoint.next_ordinal += 1,
            1 => checkpoint.last_page_sha256 = "b".repeat(64),
            _ => checkpoint.cursor.push('0'),
        }
        assert!(matches!(
            FileNamespaceSnapshot::resume_from_checkpoint(
                fixture.root.path(),
                fixture.source.clone(),
                query(1),
                None,
                PAGE_BYTES,
                &checkpoint,
            ),
            Err(NamespaceSnapshotError::InvalidCheckpoint)
        ));
    }
    let mut different_query = query(2);
    different_query.filters.insert(NamespaceFilter::EntryKind {
        native_kind: "file".into(),
    });
    assert!(matches!(
        FileNamespaceSnapshot::resume_from_checkpoint(
            fixture.root.path(),
            fixture.source.clone(),
            different_query,
            None,
            PAGE_BYTES,
            &saved,
        ),
        Err(NamespaceSnapshotError::InvalidCheckpoint)
    ));
}

#[test]
fn persisted_checkpoint_survives_cursor_eviction_but_retains_expiration() {
    let fixture = Fixture::new(300);
    let mut original = open(&fixture, 1);
    let first = original.page(None).unwrap();
    let checkpoint = original.checkpoint(&fixture.control(), &first).unwrap();
    let mut cursor = first.next_cursor;
    while let Some(token) = cursor {
        cursor = original.page(Some(&token)).unwrap().next_cursor;
    }
    assert!(matches!(
        original.page(Some(&checkpoint.cursor)),
        Err(NamespaceSnapshotError::UnknownCursor)
    ));
    drop(original);
    let mut restored = FileNamespaceSnapshot::resume_from_checkpoint(
        fixture.root.path(),
        fixture.source.clone(),
        query(1),
        None,
        PAGE_BYTES,
        &checkpoint,
    )
    .unwrap();
    let page = restored.page(None).unwrap();
    assert_eq!(page.first_ordinal, 1);
    assert_eq!(page.entries[0].id.0, "entry-000001");
    let mut expiring = FileNamespaceSnapshot::open_with_cursor_ttl(
        fixture.root.path(),
        fixture.source.clone(),
        query(1),
        None,
        PAGE_BYTES,
        Duration::from_secs(1),
    )
    .unwrap();
    let page = expiring.page(None).unwrap();
    let expired = expiring.checkpoint(&fixture.control(), &page).unwrap();
    drop(expiring);
    std::thread::sleep(Duration::from_millis(1100));
    assert!(matches!(
        FileNamespaceSnapshot::resume_from_checkpoint(
            fixture.root.path(),
            fixture.source.clone(),
            query(1),
            None,
            PAGE_BYTES,
            &expired,
        ),
        Err(NamespaceSnapshotError::CursorExpired)
    ));
}

#[test]
fn checkpoint_rejects_writers_bound_to_a_different_source_or_case() {
    let fixture = Fixture::new(3);
    let mut original = open(&fixture, 1);
    let page = original.page(None).unwrap();
    let other_source = persistence_source::SourceWriteSession::open_or_create(
        fixture.root.path(),
        &domain::DataSourceId("different-source".into()),
    )
    .unwrap();
    assert!(matches!(
        original.checkpoint(&other_source, &page),
        Err(NamespaceSnapshotError::SourceInvalidated),
    ));
    let other_case = Fixture::new(3);
    let same_source_id = persistence_source::SourceWriteSession::open_or_create(
        other_case.root.path(),
        &domain::DataSourceId(fixture.source.source_id.clone()),
    )
    .unwrap();
    assert!(matches!(
        original.checkpoint(&same_source_id, &page),
        Err(NamespaceSnapshotError::SourceInvalidated),
    ));
    original.checkpoint(&fixture.control(), &page).unwrap();
}

#[test]
fn checkpoint_receipt_objects_are_verified_before_rebuilding_the_cursor() {
    let fixture = Fixture::new(3);
    let mut original = open(&fixture, 1);
    let page = original.page(None).unwrap();
    let checkpoint = original.checkpoint(&fixture.control(), &page).unwrap();
    drop(original);
    let native = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &fixture.source.source_id,
    )
    .unwrap();
    let address = artifact_storage::ObjectAddress::parse(&checkpoint.receipt_sha256).unwrap();
    let path = native.artifacts().object_path(&address);
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    assert!(matches!(
        FileNamespaceSnapshot::resume_from_checkpoint(
            fixture.root.path(),
            fixture.source.clone(),
            query(1),
            None,
            PAGE_BYTES,
            &checkpoint,
        ),
        Err(NamespaceSnapshotError::Artifact(
            artifact_storage::ArtifactStorageError::DigestMismatch { .. }
        ))
    ));
}

#[test]
fn newly_addressed_receipt_cannot_forge_a_different_native_ordinal() {
    let fixture = Fixture::new(3);
    let mut original = open(&fixture, 1);
    let page = original.page(None).unwrap();
    let checkpoint = original.checkpoint(&fixture.control(), &page).unwrap();
    let native = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &fixture.source.source_id,
    )
    .unwrap();
    let address = artifact_storage::ObjectAddress::parse(&checkpoint.receipt_sha256).unwrap();
    let mut receipt: serde_json::Value =
        serde_json::from_slice(&native.artifacts().read(&address).unwrap()).unwrap();
    let previous = receipt["input"]["previousPageSha256"]
        .as_str()
        .unwrap()
        .to_owned();
    let identity = domain::structure::canonical_identity(
        "file-namespace-page-v1",
        &(
            &page.snapshot_id,
            &page.query_sha256,
            1000u64,
            previous,
            &page.entries,
            false,
        ),
    )
    .unwrap();
    let hash = identity
        .strip_prefix("file-namespace-page-v1-")
        .unwrap()
        .to_owned();
    receipt["input"]["ordinal"] = serde_json::json!(1000);
    receipt["page"]["firstOrdinal"] = serde_json::json!(1000);
    receipt["page"]["pageSha256"] = serde_json::json!(hash);
    receipt["next"]["ordinal"] = serde_json::json!(1001);
    receipt["next"]["previousPageSha256"] = receipt["page"]["pageSha256"].clone();
    let binding = receipt["cursorBinding"].as_str().unwrap();
    let cursor = domain::structure::canonical_identity(
        "file-namespace-cursor-v1",
        &(binding, &receipt["next"]),
    )
    .unwrap();
    receipt["page"]["nextCursor"] = serde_json::json!(cursor);
    let writer = fixture.control();
    let writable = persistence_source::runtime::open_source_for_build(
        &writer,
        &domain::DataSourceId(fixture.source.source_id.clone()),
    )
    .unwrap();
    let stored = writable
        .artifacts()
        .put_bytes(&serde_json::to_vec(&receipt).unwrap())
        .unwrap();
    let forged = source_kernel::source_runtime::NamespaceCheckpoint {
        receipt_sha256: stored.address.as_str().into(),
        cursor: receipt["page"]["nextCursor"].as_str().unwrap().into(),
        last_page_sha256: receipt["page"]["pageSha256"].as_str().unwrap().into(),
        next_ordinal: 1001,
    };
    assert!(matches!(
        FileNamespaceSnapshot::resume_from_checkpoint(
            fixture.root.path(),
            fixture.source.clone(),
            query(1),
            None,
            PAGE_BYTES,
            &forged,
        ),
        Err(NamespaceSnapshotError::InvalidCheckpoint)
    ));
}
