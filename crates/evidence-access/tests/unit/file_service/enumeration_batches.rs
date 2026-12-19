use super::*;
use domain::FileEntry;
use evidence_core::LogicalFsReader;
use infrastructure::constants::FILE_INSERT_BATCH_SIZE;
use persistence_source::repositories::FileRepo;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

crate::native_source_test_support!();

fn add_files(root: &std::path::Path, prefix: &str, count: usize) -> BTreeSet<String> {
    std::fs::create_dir_all(root).unwrap();
    (0..count)
        .map(|index| {
            let name = format!("{prefix}-{index:05}.bin");
            std::fs::write(root.join(&name), [index as u8]).unwrap();
            name
        })
        .collect()
}

fn walk(reader: &LogicalFsReader) -> (Vec<FileEntry>, EnumerationStats) {
    let source = DataSourceId("batch-source".into());
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/walker-tests");
    std::fs::create_dir_all(&workspace).unwrap();
    super::catalog_walk::with_catalog_walk(
        super::catalog_walk::WalkSettings {
            source: &source,
            root: FileEntryId("root".into()),
            root_path: String::new(),
            workspace: &workspace,
            cancel: &AtomicBool::new(false),
            deadline_unix_ms: None,
            progress: None,
        },
        super::catalog_walk::WalkReader::Borrowed(reader),
        |walker| {
            let mut rows = Vec::new();
            while let Some(batch) = walker.next_batch()? {
                assert!(batch.len() <= FILE_INSERT_BATCH_SIZE);
                rows.extend(batch);
            }
            Ok(rows)
        },
    )
    .unwrap()
}

#[test]
fn real_directory_preserves_children_across_batch_boundaries() {
    for count in [499, 500, 501, 2000] {
        let root = tempfile::tempdir().unwrap();
        let expected = add_files(root.path(), "item", count);
        let reader = LogicalFsReader::open(root.path(), "batch-files").unwrap();
        let (rows, stats) = walk(&reader);
        let actual = rows
            .into_iter()
            .map(|row| row.path)
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected);
        assert_eq!(stats.file_count, count as u64);
        assert_eq!(stats.dir_count, 1);
        assert_eq!(stats.total_size, count as u64);
    }
}

#[test]
fn real_nested_directories_preserve_pending_children_and_directory_queue() {
    let root = tempfile::tempdir().unwrap();
    let mut expected = add_files(root.path(), "root", 503);
    for (relative, prefix, count) in [("a", "a", 503), ("b", "b", 1001), ("b/nested", "c", 503)] {
        let names = add_files(&root.path().join(relative), prefix, count);
        expected.extend(names.into_iter().map(|name| format!("{relative}/{name}")));
    }
    let reader = LogicalFsReader::open(root.path(), "nested-files").unwrap();
    let (rows, stats) = walk(&reader);
    let actual = rows
        .iter()
        .filter(|row| row.is_file())
        .map(|row| row.path.clone())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual, expected);
    assert_eq!(stats.file_count, expected.len() as u64);
    assert_eq!(stats.total_size, expected.len() as u64);
    assert_eq!(stats.dir_count, 4);
    assert_eq!(rows.len(), expected.len() + 3);
}

#[test]
fn native_catalog_persists_every_file_after_multiple_batches() {
    let root = tempfile::tempdir().unwrap();
    let expected = add_files(root.path(), "stored", 2000);
    let reader = LogicalFsReader::open(root.path(), "native-files").unwrap();
    let fixture = test_support::NativeSourceFixture::new("batch-source", "batch-case");
    let stats = enumerate_filesystem(
        &fixture.connection,
        &DataSourceId(fixture.source_id.clone()),
        &reader,
    )
    .unwrap();
    assert_eq!(stats.file_count, 2000);
    let mut paths = BTreeSet::new();
    FileRepo::new(&fixture.connection)
        .visit_all(None, |entry| {
            if entry.is_file() {
                paths.insert(entry.path);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(paths, expected);
    assert_eq!(
        FileRepo::new(&fixture.connection).count_all().unwrap(),
        2001
    );
}

#[test]
fn logical_catalog_uses_an_incremental_budget_below_the_old_phase_floor() {
    use source_kernel::resources::{ResourcePool, Resources, MIB};

    let root = tempfile::tempdir().unwrap();
    add_files(root.path(), "metered", 100);
    let reader = LogicalFsReader::open(root.path(), "metered-files").unwrap();
    let fixture = test_support::NativeSourceFixture::new("budget-source", "budget-case");
    let source = DataSourceId(fixture.source_id.clone());
    let pool = ResourcePool::new(Resources {
        bytes: 2 * MIB,
        ..Resources::default()
    });
    let _scope = pool.enter();
    let stats = enumerate_filesystem(&fixture.connection, &source, &reader).unwrap();
    assert_eq!(stats.file_count, 100);
    assert_eq!(FileRepo::new(&fixture.connection).count_all().unwrap(), 101);
    let (current, peak) = pool.snapshot();
    assert_eq!(current, Resources::default());
    assert!((1..=2 * MIB).contains(&peak.bytes), "peak={peak:?}");
}

#[test]
fn cancellation_does_not_consume_more_pending_children_or_change_counts() {
    let root = tempfile::tempdir().unwrap();
    add_files(root.path(), "cancel", 2000);
    let reader = LogicalFsReader::open(root.path(), "cancel-files").unwrap();
    let source = DataSourceId("batch-source".into());
    let cancel = AtomicBool::new(false);
    let (_, stats) = super::catalog_walk::with_catalog_walk(
        super::catalog_walk::WalkSettings {
            source: &source,
            root: FileEntryId("root".into()),
            root_path: String::new(),
            workspace: root.path(),
            cancel: &cancel,
            deadline_unix_ms: None,
            progress: None,
        },
        super::catalog_walk::WalkReader::Borrowed(&reader),
        |walker| {
            let first = walker.next_batch()?.unwrap();
            assert_eq!(first.len(), FILE_INSERT_BATCH_SIZE);
            cancel.store(true, Ordering::Release);
            assert!(walker.next_batch().is_err());
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(stats.file_count, FILE_INSERT_BATCH_SIZE as u64);
    assert_eq!(stats.total_size, FILE_INSERT_BATCH_SIZE as u64);
}

#[test]
fn cancelled_native_enumeration_does_not_publish_partial_batches() {
    let root = tempfile::tempdir().unwrap();
    add_files(root.path(), "transaction", 2000);
    let reader = LogicalFsReader::open(root.path(), "cancel-native").unwrap();
    let fixture = test_support::NativeSourceFixture::new("batch-source", "batch-case");
    let cancel = AtomicBool::new(false);
    let callbacks = AtomicUsize::new(0);
    let progress = |_: u32| {
        if callbacks.fetch_add(1, Ordering::AcqRel) >= 5 {
            cancel.store(true, Ordering::Release);
        }
    };
    let result = enumerate_filesystem_with_root_name_and_cancel(
        &fixture.connection,
        &DataSourceId(fixture.source_id.clone()),
        &reader,
        None,
        Some(&progress),
        Some(&cancel),
    );
    assert!(result.is_err());
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(FileRepo::new(&fixture.connection).count_all().unwrap(), 0);
}

#[test]
fn explicit_catalog_cancellation_preserves_committed_catalog() {
    let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../output/repair-2026-11-13/import");
    std::fs::create_dir_all(&scratch).unwrap();
    let root = tempfile::tempdir_in(scratch).unwrap();
    let original = root.path().join("original");
    add_files(&original, "kept", 3);
    let fixture = test_support::NativeSourceFixture::new("batch-source", "batch-case");
    let source = DataSourceId(fixture.source_id.clone());
    enumerate_filesystem(
        &fixture.connection,
        &source,
        &LogicalFsReader::open(&original, "original").unwrap(),
    )
    .unwrap();
    let before = FileRepo::new(&fixture.connection).count_all().unwrap();
    let replacement = root.path().join("replacement");
    add_files(&replacement, "cancel", 2000);
    let cancel = AtomicBool::new(false);
    let callbacks = AtomicUsize::new(0);
    let progress = |_: u32| {
        if callbacks.fetch_add(1, Ordering::AcqRel) >= 5 {
            cancel.store(true, Ordering::Release);
        }
    };
    let catalog = persistence_source::runtime::open_source_read_write_at_path(
        fixture.source_dir.join("source.fjall"),
    )
    .unwrap();
    let error = enumerate_filesystem_with_root_name_and_cancel_with_catalog(
        &fixture.connection,
        &source,
        &LogicalFsReader::open(&replacement, "replacement").unwrap(),
        None,
        Some(&progress),
        Some(&cancel),
        None,
        &catalog,
    )
    .err()
    .expect("enumeration must be cancelled");
    assert!(matches!(error, DbError::ReadCancelled));
    assert!(callbacks.load(Ordering::Acquire) >= 6);
    assert_eq!(
        FileRepo::new(&fixture.connection).count_all().unwrap(),
        before
    );
    let mut files = BTreeSet::new();
    FileRepo::new(&fixture.connection)
        .visit_all(None, |entry| {
            if entry.is_file() {
                files.insert(entry.name);
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        files,
        BTreeSet::from([
            "kept-00000.bin".into(),
            "kept-00001.bin".into(),
            "kept-00002.bin".into()
        ])
    );
}
