use super::super::*;
use super::fixture;
use evidence_core::reader::ReaderAllocationScope;
use source_kernel::resources::{ResourcePool, Resources, MIB};
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Reads {
    count: Mutex<usize>,
    changed: Condvar,
}
impl Reads {
    fn wait(&self, expected: usize) {
        let (count, timeout) = self
            .changed
            .wait_timeout_while(
                self.count.lock().unwrap(),
                Duration::from_secs(5),
                |count| *count < expected,
            )
            .unwrap();
        assert!(
            !timeout.timed_out(),
            "only {} reads, expected {expected}",
            *count
        );
    }
}
struct Reader {
    cursor: Cursor<Arc<[u8]>>,
    info: evidence_core::ReaderInfo,
    reads: Arc<Reads>,
    head: Option<Arc<(Mutex<bool>, Condvar)>>,
    panic: bool,
}
impl Read for Reader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.len() > 1024 {
            *self.reads.count.lock().unwrap() += 1;
            self.reads.changed.notify_all();
            if self.cursor.position() == fixture::MFT_OFFSET as u64 {
                if self.panic {
                    panic!("injected MFT reader panic");
                }
                if let Some(head) = &self.head {
                    let _guard = head
                        .1
                        .wait_while(head.0.lock().unwrap(), |release| !*release)
                        .unwrap();
                }
            }
        }
        self.cursor.read(bytes)
    }
}
impl Seek for Reader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.cursor.seek(position)
    }
}
impl evidence_core::EvidenceReader for Reader {
    fn info(&self) -> &evidence_core::ReaderInfo {
        &self.info
    }
}
struct Factory {
    data: Arc<[u8]>,
    reads: Arc<Reads>,
    head: Option<Arc<(Mutex<bool>, Condvar)>>,
    panic: bool,
    pool: ResourcePool,
    readers: usize,
}
impl EvidenceReaderFactory for Factory {
    fn open_reader(&self) -> io::Result<Box<dyn evidence_core::EvidenceReader>> {
        Ok(Box::new(Reader {
            cursor: Cursor::new(self.data.clone()),
            info: evidence_core::ReaderInfo {
                path: "memory".into(),
                size: self.data.len() as u64,
                kind: "raw".into(),
            },
            reads: self.reads.clone(),
            head: self.head.clone(),
            panic: self.panic,
        }))
    }
    fn logical_size(&self) -> u64 {
        self.data.len() as u64
    }
    fn preferred_read_granularity(&self) -> usize {
        512
    }
    fn capabilities(&self) -> evidence_core::ReaderCapabilities {
        evidence_core::ReaderCapabilities {
            max_concurrent_readers: self.readers,
            ..Default::default()
        }
    }
    fn reader_scope(&self) -> Option<Arc<dyn ReaderAllocationScope>> {
        Some(Arc::new(source_kernel::source_runtime::WorkspaceAdmission(
            self.pool.clone(),
        )))
    }
}
fn factory(readers: usize) -> Factory {
    Factory {
        data: fixture::image(40_003).into(),
        reads: Arc::new(Reads::default()),
        head: None,
        panic: false,
        readers,
        pool: ResourcePool::new(Resources {
            bytes: 256 * MIB,
            cpu: readers as u64,
            ..Default::default()
        }),
    }
}
fn run(
    factory: &Factory,
    limit: u64,
    consume: impl FnMut(&mut MftBatch, &mut PhaseRecorder) -> Result<(), ParallelEnumError>,
) -> Result<(), ParallelEnumError> {
    let _scope = factory.pool.enter();
    let mut profile = PhaseRecorder::new(None, Some(0));
    let mut scan = super::super::super::mft_scan::prepare_mft_scan_from_reader(
        factory.open_reader().unwrap(),
        0,
        &mut profile,
    )
    .unwrap();
    collect_batches_with_budget(
        &mut scan,
        Some(factory),
        factory.readers,
        &AtomicBool::new(false),
        None,
        &mut profile,
        limit,
        consume,
    )
}

#[test]
fn one_reader_overlaps_the_single_consumer_without_a_free_cpu_slot() {
    let factory = factory(1);
    let mut seen = 0;
    run(&factory, 256 * MIB, |batch, _| {
        seen += batch.scanned_records;
        if batch.start_record == 0 {
            // The producer can execute the next batch while this one is retained.
            factory.reads.wait(2);
            assert!(
                factory.pool.snapshot().0.bytes > 0,
                "consuming batch remains charged"
            );
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, 40_003);
    assert_eq!(factory.pool.snapshot().0, Resources::default());
    assert_eq!(factory.pool.snapshot().1.cpu, 1);
}

#[test]
fn slow_head_allows_later_ranges_within_the_byte_budget() {
    let mut factory = factory(4);
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    factory.head = Some(gate.clone());
    let per_batch = 10_000
        * (3 * 1024
            + 2 * std::mem::size_of::<evidence_access::structure_access::MftRecord>() as u64)
        + 2048;
    std::thread::scope(|scope| {
        let reads = &factory.reads;
        scope.spawn(move || {
            let (count, timeout) = reads
                .changed
                .wait_timeout_while(
                    reads.count.lock().unwrap(),
                    Duration::from_secs(5),
                    |count| *count < 4,
                )
                .unwrap();
            let reached = !timeout.timed_out();
            let (count, _) = reads
                .changed
                .wait_timeout(count, Duration::from_millis(30))
                .unwrap();
            let count = *count;
            *gate.0.lock().unwrap() = true;
            gate.1.notify_all();
            assert!(reached, "head test failed to start four admitted reads");
            assert!(count >= 4);
        });
        let mut ranges = std::collections::BTreeMap::new();
        run(&factory, per_batch * 4, |batch, _| {
            assert!(ranges
                .insert(batch.start_record, batch.scanned_records)
                .is_none());
            assert!(factory.pool.snapshot().0.bytes <= per_batch * 4);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            ranges.into_iter().collect::<Vec<_>>(),
            [
                (0, 10_000),
                (10_000, 10_000),
                (20_000, 10_000),
                (30_000, 10_000),
                (40_000, 3),
            ]
        );
    });
    assert_eq!(factory.pool.snapshot().0, Resources::default());
}

#[test]
fn slow_consumer_allows_reads_up_to_the_shared_credit_window() {
    let mut factory = factory(4);
    factory.data = fixture::image(80_003).into();
    let per_batch = 10_000
        * (3 * 1024
            + 2 * std::mem::size_of::<evidence_access::structure_access::MftRecord>() as u64)
        + 2048;
    let limit = per_batch * 7;
    let mut next = 0;
    run(&factory, limit, |batch, _| {
        if next == 0 {
            // One consuming batch and six admitted in flight; a single-slot
            // channel stops four producers before the seventh read can start.
            factory.reads.wait(7);
            assert!(factory.pool.snapshot().0.bytes <= limit);
        }
        next += batch.scanned_records;
        Ok(())
    })
    .unwrap();
    assert_eq!(next, 80_003);
    assert_eq!(factory.pool.snapshot().0, Resources::default());
}

#[test]
fn full_channel_sink_error_or_panic_joins_and_releases_every_lease() {
    for panic in [false, true] {
        let factory = factory(4);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(&factory, 256 * MIB, |_, _| {
                factory.reads.wait(4);
                if panic {
                    panic!("injected consumer panic");
                }
                Err(ParallelEnumError::MftParams("injected sink error".into()))
            })
        }));
        assert!(result.is_err() || result.unwrap().is_err());
        assert_eq!(factory.pool.snapshot().0, Resources::default());
    }
}

#[test]
fn worker_panic_becomes_typed_error_after_join_and_one_credit_makes_progress() {
    let mut factory = factory(4);
    factory.panic = true;
    assert!(matches!(
        run(&factory, 256 * MIB, |_, _| Ok(())),
        Err(ParallelEnumError::Filesystem(_))
    ));
    assert_eq!(factory.pool.snapshot().0, Resources::default());
    factory.panic = false;
    let one_record = 3 * 1024
        + 2 * std::mem::size_of::<evidence_access::structure_access::MftRecord>() as u64
        + 2048;
    let mut scanned = 0;
    run(&factory, one_record * 32, |batch, _| {
        scanned += batch.scanned_records;
        Ok(())
    })
    .unwrap();
    assert_eq!(scanned, 40_003);
    assert_eq!(factory.pool.snapshot().0, Resources::default());
}
