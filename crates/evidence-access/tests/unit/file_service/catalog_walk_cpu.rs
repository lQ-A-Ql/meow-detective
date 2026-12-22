use super::*;
use crossbeam_channel::bounded;
use domain::FileEntryId;
use evidence_core::{FileRangeMode, FileSeekMode, FileSystemReadCapabilities, FsNode};
use std::sync::{atomic::AtomicUsize, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Reads {
    completed: Mutex<usize>,
    changed: Condvar,
    active: AtomicUsize,
    peak: AtomicUsize,
}
struct Reader(Arc<Reads>);
impl FileSystemReader for Reader {
    fn read_capabilities(&self) -> FileSystemReadCapabilities {
        FileSystemReadCapabilities {
            range: FileRangeMode::Unavailable,
            seek: FileSeekMode::Unavailable,
        }
    }
    fn root(&self) -> io::Result<FsNode> {
        Ok(evidence_core::filesystem::root_node())
    }
    fn list_children(&self, _: &str) -> io::Result<Vec<FsNode>> {
        let active = self.0.active.fetch_add(1, Ordering::AcqRel) + 1;
        self.0.peak.fetch_max(active, Ordering::AcqRel);
        std::thread::sleep(Duration::from_millis(5));
        self.0.active.fetch_sub(1, Ordering::AcqRel);
        *self.0.completed.lock().unwrap() += 1;
        self.0.changed.notify_all();
        Ok(Vec::new())
    }
    fn open_file(&self, _: &str) -> io::Result<Box<dyn io::Read>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn data_source_name(&self) -> &str {
        "cpu-test"
    }
}
fn work(index: usize) -> DirectoryWork {
    DirectoryWork {
        parent: FileEntryId(index.to_string()),
        path: format!("/{index}"),
        depth: 0,
    }
}
fn pool() -> ResourcePool {
    ResourcePool::new(Resources {
        cpu: 1,
        ..Default::default()
    })
}

#[test]
fn directory_workers_share_one_cpu_and_return_it_before_a_full_result_send() {
    let pool = pool();
    let _scope = pool.enter();
    let reads = Arc::new(Reads::default());
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let (work_tx, work_rx) = bounded(4);
        let (result_tx, result_rx) = bounded(1);
        for _ in 0..4 {
            spawn(
                scope,
                work_rx.clone(),
                result_tx.clone(),
                Box::new(Reader(reads.clone())),
                stop.clone(),
                &cancel,
                None,
            );
        }
        for index in 0..4 {
            work_tx.send(work(index)).unwrap();
        }
        drop(work_tx);
        drop(result_tx);
        let (completed, timeout) = reads
            .changed
            .wait_timeout_while(
                reads.completed.lock().unwrap(),
                Duration::from_secs(5),
                |count| *count < 4,
            )
            .unwrap();
        let completed = *completed;
        if timeout.timed_out() {
            stop.store(true, Ordering::Release);
            drop(result_rx);
            panic!("only {completed} tasks finished before result-channel drain");
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while pool.snapshot().0.cpu != 0 {
            if Instant::now() >= deadline {
                stop.store(true, Ordering::Release);
                drop(result_rx);
                panic!("blocked send retained CPU");
            }
            std::thread::yield_now();
        }
        assert_eq!(reads.peak.load(Ordering::Acquire), 1);
        for _ in 0..4 {
            result_rx
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
        }
    });
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(pool.snapshot().1.cpu, 1);
}

#[test]
fn directory_cpu_wait_observes_cancel_or_consumer_stop_without_running_reads() {
    for cancelled in [false, true] {
        let pool = pool();
        let _scope = pool.enter();
        let held = pool
            .try_acquire(
                Resources {
                    cpu: 1,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = AtomicBool::new(false);
        let reads = Arc::new(Reads::default());
        let started = Instant::now();
        std::thread::scope(|scope| {
            let (work_tx, work_rx) = bounded(1);
            let (result_tx, result_rx) = bounded(1);
            spawn(
                scope,
                work_rx,
                result_tx,
                Box::new(Reader(reads.clone())),
                stop.clone(),
                &cancel,
                None,
            );
            work_tx.send(work(0)).unwrap();
            drop(work_tx);
            if cancelled {
                cancel.store(true, Ordering::Release);
            } else {
                stop.store(true, Ordering::Release);
            }
            pool.changes().notify();
            if cancelled {
                assert!(matches!(
                    result_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
                    Err(DbError::ReadCancelled)
                ));
            } else {
                drop(result_rx);
            }
        });
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(reads.active.load(Ordering::Acquire), 0);
        assert_eq!(*reads.completed.lock().unwrap(), 0);
        drop(held);
        assert_eq!(pool.snapshot().0, Resources::default());
    }
}
