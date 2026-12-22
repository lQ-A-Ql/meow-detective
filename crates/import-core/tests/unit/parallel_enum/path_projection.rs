use super::*;
use crate::parallel_enum::ntfs::{arena::Scanned, batch_pipeline::MftBatch, enrichment::ReadPlan};
use crate::parallel_enum::tests::ntfs_fixture;
use evidence_access::structure_access::NtfsDirectoryEntry;
use fs_ntfs::mft_scanner::MftRecordParser;
use std::collections::{HashSet, VecDeque};

fn records() -> MftBatch {
    let image = ntfs_fixture::image(32);
    let mut parser = MftRecordParser::new(1024, 512);
    let records = image[ntfs_fixture::MFT_OFFSET..]
        .as_chunks::<1024>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(i, record)| parser.parse(record, i as u64))
        .collect();
    MftBatch {
        start_record: 0,
        scanned_records: 32,
        logical_bytes: 32 * 1024,
        records,
        lease: None,
    }
}

fn arena() -> Arena {
    let mut scan = Scanned::default();
    scan.accept(&mut records()).unwrap();
    scan.complete(32).unwrap()
}

fn output(arena: Arena) -> Vec<FileEntryRecord> {
    let cancel = AtomicBool::new(false);
    let mut projection = Projection::prepare(arena, &cancel, None).unwrap();
    projection.validate(&cancel, None).unwrap();
    let mut rows = Vec::new();
    while let Some((batch, _hold)) = projection
        .next_batch("s", 4, "root", &cancel, None, 3)
        .unwrap()
    {
        rows.extend(batch);
    }
    rows
}

fn entry(id: u64, name: &str, is_dir: bool) -> NtfsDirectoryEntry {
    NtfsDirectoryEntry {
        mft_ref: id,
        name: name.into(),
        is_dir,
        size: 12,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: true,
    }
}

#[test]
fn projecting_a_ready_partition_waits_for_the_shared_cpu_permit() {
    let limits = Resources {
        cpu: 1,
        bytes: 64 * 1024 * 1024,
        metadata: 64 * 1024 * 1024,
        ..Default::default()
    };
    let root = source_kernel::resources::ResourcePool::new(limits);
    let workspace = root.bounded_scope(limits, None).unwrap();
    let pool = workspace.pool();
    let _scope = pool.enter();
    let data = arena();
    let held = pool
        .try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    std::thread::scope(|threads| {
        let worker = threads.spawn(|| {
            let _scope = pool.enter();
            output(data)
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let initial = pool.snapshot().0.bytes;
        while pool.snapshot().0.bytes <= initial
            && !worker.is_finished()
            && std::time::Instant::now() < deadline
        {
            std::thread::yield_now();
        }
        drop(held);
        let rows = worker.join().unwrap();
        assert!(rows.iter().any(|row| row.id == "mft:4:16"));
    });
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn ntfs_hardlink_representative_and_sequence_filter_preserve_mft_facts() {
    for parents in [[100, 101], [101, 100]] {
        let mut data = arena();
        let cancel = AtomicBool::new(false);
        let plan = ReadPlan {
            factory: None,
            workers: 1,
            offset: 0,
            cancel: &cancel,
            deadline: None,
        };
        let mut pending = VecDeque::new();
        let mut seen = HashSet::from([5]);
        let mut dirs = vec![
            (entry(101, "Beta", true), 3),
            (entry(100, "Alpha", true), 3),
        ];
        plan.directory(&mut data, 5, &mut dirs, &mut seen, &mut pending)
            .unwrap();
        assert_eq!(pending, [100, 101]);
        data.facts[data.index[&16]].record.encrypted = true;
        for parent in parents {
            let mut entries = vec![
                (entry(16, "stale", false), 6),
                (entry(16, "Long Name", false), 7),
                (entry(16, "LONGNA~1", false), 7),
            ];
            plan.directory(&mut data, parent, &mut entries, &mut seen, &mut pending)
                .unwrap();
        }
        let rows = output(data);
        assert_eq!(rows.iter().filter(|r| r.id == "mft:4:16").count(), 1);
        let file = rows.iter().find(|r| r.id == "mft:4:16").unwrap();
        assert_eq!(file.path, "Alpha/Long Name");
        assert_eq!(file.parent_id.as_deref(), Some("mft:4:100"));
        assert_eq!(file.ext.as_deref(), Some("txt"));
        assert_eq!(file.encrypted, Some(true));
        assert_eq!(file.partition_index, Some(4));
    }
}

#[test]
fn deleted_subtree_and_reused_parent_have_distinct_paths() {
    let mut data = arena();
    let parent = &mut data.facts[data.index[&16]].record;
    parent.parent_ref = 99;
    parent.deleted = true;
    parent.is_dir = true;
    parent.name = "Prefetch".into();
    for (id, sequence) in [(17, 6), (18, 7)] {
        let child = &mut data.facts[data.index[&id]].record;
        child.parent_ref = 16;
        child.parent_sequence_number = sequence;
    }
    let result = output(data);
    assert!(result.iter().any(|r| r.id == "mft:4:0" && r.name == "$MFT"));
    assert!(result
        .iter()
        .any(|r| r.path == "/$DeletedOrphans/16-Prefetch/file-17.txt"
            && r.parent_id.as_deref() == Some("mft:4:16")));
    assert!(result
        .iter()
        .any(|r| r.path == "/$Unresolved/18-file-18.txt"));
}

#[test]
fn size_reconciliation_preserves_unknown_and_unavailable_distinctions() {
    let mut data = arena();
    let original = data.stats.total_size;
    data.reconcile_size(16, Some(Some(75_497_472))).unwrap();
    data.reconcile_size(17, None).unwrap();
    data.reconcile_size(18, Some(None)).unwrap();
    assert_eq!(data.stats.total_size, original - 24 + 75_497_472);
    let rows = output(data);
    for (id, size) in [(16, Some(75_497_472)), (17, None), (18, Some(12))] {
        let row = rows.iter().find(|r| r.id == format!("mft:4:{id}")).unwrap();
        assert_eq!(row.size, size);
    }
}

#[test]
fn repeated_unknown_size_and_recovery_adjust_the_total_once() {
    let mut data = arena();
    let original = data.stats.total_size;
    data.reconcile_size(16, None).unwrap();
    data.reconcile_size(16, None).unwrap();
    data.reconcile_size(16, Some(None)).unwrap();
    assert_eq!(data.stats.total_size, original - 12);
    data.reconcile_size(16, Some(Some(0))).unwrap();
    data.reconcile_size(17, None).unwrap();
    data.reconcile_size(17, Some(Some(44))).unwrap();
    assert_eq!(data.stats.total_size, original - 24 + 44);
    let rows = output(data);
    assert_eq!(
        rows.iter().find(|r| r.id == "mft:4:16").unwrap().size,
        Some(0)
    );
    assert_eq!(
        rows.iter().find(|r| r.id == "mft:4:17").unwrap().size,
        Some(44)
    );
}

#[test]
fn invalid_roots_cycles_and_path_limits_fail_before_output() {
    let mut batch = records();
    batch.records.retain(|r| r.record_number != 5);
    let mut scan = Scanned::default();
    scan.accept(&mut batch).unwrap();
    assert!(scan.complete(32).is_err());
    let cancel = AtomicBool::new(false);
    let mut data = arena();
    for (id, parent) in [(16, 17), (17, 16)] {
        let item = &mut data.facts[data.index[&id]].record;
        item.is_dir = true;
        item.parent_ref = parent;
        item.parent_sequence_number = 7;
    }
    let mut tree = Projection::prepare(data, &cancel, None).unwrap();
    assert!(matches!(
        tree.validate(&cancel, None),
        Err(Error::MftParams(_))
    ));
    let mut data = arena();
    data.facts[data.index[&16]].record.name = "x".repeat(MAX_PATH + 1);
    let mut tree = Projection::prepare(data, &cancel, None).unwrap();
    assert!(matches!(
        tree.validate(&cancel, None),
        Err(Error::MftResourceLimit(_))
    ));
}
