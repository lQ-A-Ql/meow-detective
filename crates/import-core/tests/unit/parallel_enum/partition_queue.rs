use super::*;
use crate::parallel_enum::tests::fake_partition_work;
use evidence_core::{EvidenceReaderFactory, ReaderCapabilities, SharedReaderFactory};
use std::sync::{atomic::AtomicUsize, Arc};

struct Factory;
impl EvidenceReaderFactory for Factory {
    fn open_reader(&self) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
    fn logical_size(&self) -> u64 {
        0
    }
    fn preferred_read_granularity(&self) -> usize {
        512
    }
    fn capabilities(&self) -> ReaderCapabilities {
        ReaderCapabilities::default()
    }
}
fn work(index: usize, factory: Option<SharedReaderFactory>) -> PartitionWork {
    let mut work = fake_partition_work(
        index,
        1,
        Duration::ZERO,
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    work.reader_factory = factory;
    work
}

#[test]
fn serial_source_does_not_suppress_independent_partition_and_releases_on_drop() {
    let same: SharedReaderFactory = Arc::new(Factory);
    let other: SharedReaderFactory = Arc::new(Factory);
    let queue = PartitionQueue::new(vec![
        work(0, Some(same.clone())),
        work(1, Some(same)),
        work(2, Some(other)),
    ]);
    let cancel = AtomicBool::new(false);
    let (first, first_lease) = queue.take(&cancel, None).unwrap().unwrap();
    assert_eq!(first.index, 0);
    let (independent, independent_lease) = queue.take(&cancel, None).unwrap().unwrap();
    assert_eq!(independent.index, 2);
    drop(first_lease);
    assert_eq!(queue.take(&cancel, None).unwrap().unwrap().0.index, 1);
    drop(independent_lease);
    assert!(queue.take(&cancel, None).unwrap().is_none());
}

#[test]
fn serial_capability_does_not_fold_the_partition_thread_count() {
    let partitions = vec![
        work(0, None),
        work(1, Some(Arc::new(Factory))),
        work(2, None),
    ];
    assert_eq!(
        crate::parallel_enum::effective_worker_count(&partitions, 3),
        3
    );
    assert_eq!(
        crate::parallel_enum::effective_worker_count(&partitions, 1),
        1
    );
}

#[test]
fn full_domain_queue_can_be_stopped_and_cancelled() {
    let queue = PartitionQueue::new(vec![work(0, None), work(1, None)]);
    let cancel = AtomicBool::new(false);
    let (_, lease) = queue.take(&cancel, None).unwrap().unwrap();
    queue.stop();
    assert!(queue.take(&cancel, None).unwrap().is_none());
    cancel.store(true, Ordering::Release);
    assert!(matches!(
        queue.take(&cancel, None),
        Err(ParallelEnumError::Cancelled)
    ));
    drop(lease);
}
