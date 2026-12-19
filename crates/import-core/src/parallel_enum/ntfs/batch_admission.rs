use super::batch_pipeline::{MftBatchLease, OrderedMftWindow};
use super::mft_scan::{MftScan, MFT_READ_CHUNK_RECORDS};
use crate::parallel_enum::ParallelEnumError;
use evidence_access::structure_access::MftRecord;
use evidence_core::reader::{ReaderAllocationScope, ReaderResourceHold};
use evidence_core::EvidenceReaderFactory;
use source_kernel::resources::{current_pool, ResourceError, ResourcePool, Resources};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

pub(super) const RECHECK: Duration = Duration::from_millis(10);
pub(super) type Hold = Arc<dyn ReaderResourceHold>;

pub(super) struct BatchAdmission<'a> {
    pub(super) window: OrderedMftWindow,
    pub(super) stop: AtomicBool,
    pub(super) cancel: &'a AtomicBool,
    pub(super) deadline: Option<u64>,
    pub(super) bytes: u64,
    pub(super) chunk: u64,
    total: u64,
    next: Mutex<u64>,
    scope: Option<Arc<dyn ReaderAllocationScope>>,
    pool: ResourcePool,
}

impl<'a> BatchAdmission<'a> {
    pub(super) fn new(
        scan: &mut MftScan,
        factory: Option<&dyn EvidenceReaderFactory>,
        requested: usize,
        limit: u64,
        cancel: &'a AtomicBool,
        deadline: Option<u64>,
    ) -> Result<(Self, usize), ParallelEnumError> {
        let per_record =
            3 * u64::from(scan.record_size()) + 2 * std::mem::size_of::<MftRecord>() as u64;
        let scratch = 2 * u64::from(scan.record_size());
        scan.chunk_records = MFT_READ_CHUNK_RECORDS.min(limit.saturating_sub(scratch) / per_record);
        if scan.chunk_records == 0 {
            return Err(ParallelEnumError::MftResourceLimit(
                "MFT window cannot hold one record",
            ));
        }
        let bytes = scan.chunk_records * per_record + scratch;
        let chunks = scan.total_records().div_ceil(scan.chunk_records) as usize;
        let desired = factory
            .map_or(1, |f| {
                let c = f.capabilities();
                if c.independent_cursor && c.stable_snapshot {
                    requested.max(1).min(c.max_concurrent_readers.max(1))
                } else {
                    1
                }
            })
            .min(chunks);
        let capacity = (limit / bytes)
            .min(desired.saturating_mul(2) as u64)
            .min(chunks as u64) as usize;
        Ok((
            Self {
                window: OrderedMftWindow::new(capacity),
                stop: AtomicBool::new(false),
                cancel,
                deadline,
                bytes,
                chunk: scan.chunk_records,
                total: scan.total_records(),
                next: Mutex::new(0),
                scope: factory.and_then(EvidenceReaderFactory::reader_scope),
                pool: current_pool(),
            },
            desired.min(capacity),
        ))
    }

    pub(super) fn check(&self) -> Result<(), ParallelEnumError> {
        ParallelEnumError::check_active(self.cancel, self.deadline)
    }

    pub(super) fn acquire(&self, bytes: u64, workers: u64) -> std::io::Result<Hold> {
        if let Some(scope) = &self.scope {
            scope.acquire_work(bytes, workers)
        } else {
            self.pool
                .acquire(
                    Resources {
                        bytes,
                        workers,
                        ..Default::default()
                    },
                    None,
                )
                .map(|permit| Arc::new(permit) as Hold)
                .map_err(ResourceError::into_io)
        }
    }

    /// Never wait with a partial set. Dispatch ordering prevents a slow first
    /// batch from losing its credit or admission to later sequence numbers.
    pub(super) fn next(&self) -> Result<Option<(u64, MftBatchLease, Hold)>, ParallelEnumError> {
        loop {
            self.check()?;
            if self.stop.load(Ordering::Acquire) {
                return Ok(None);
            }
            {
                let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
                if *next >= self.total {
                    return Ok(None);
                }
                if let Some(mut lease) = self.window.reserve(*next) {
                    match self.try_resources() {
                        Ok(Some((bytes, cpu))) => {
                            let start = *next;
                            *next += self.chunk.min(self.total - start);
                            lease.resources = Some(bytes);
                            return Ok(Some((start, lease, cpu)));
                        }
                        Ok(None) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            // An empty pipeline must fail rather than wait forever
                            // while holding readers required by an external owner.
                            if self.window.outstanding() == 1 {
                                return Err(ParallelEnumError::Io(error));
                            }
                        }
                        Err(error) => return Err(ParallelEnumError::Io(error)),
                    }
                }
            }
            self.window.wait(RECHECK);
        }
    }

    fn try_resources(&self) -> std::io::Result<Option<(Hold, Hold)>> {
        let bytes = self.acquire(self.bytes, 0)?;
        match self
            .pool
            .acquire(
                Resources {
                    cpu: 1,
                    ..Default::default()
                },
                None,
            )
            .map(|permit| Arc::new(permit) as Hold)
            .map_err(ResourceError::into_io)
        {
            Ok(cpu) => Ok(Some((bytes, cpu))),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }
}
