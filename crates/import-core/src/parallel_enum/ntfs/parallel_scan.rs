//! Bounded read/parse producers overlap the caller's only SQLite staging writer.
use super::batch_admission::{BatchAdmission, RECHECK};
use super::batch_pipeline::MftBatch;
use super::mft_scan::MftScan;
use crate::import_pipeline::profile::{Counters, PhaseRecorder};
use crate::parallel_enum::ParallelEnumError;
use crossbeam_channel::{bounded, Receiver, Sender};
use domain::import::benchmark::{ImportBenchmarkPhase as Phase, ImportBenchmarkState as State};
use evidence_core::EvidenceReaderFactory;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

type BatchResult = Result<MftBatch, ParallelEnumError>;
type Dispatch = (
    u64,
    super::batch_pipeline::MftBatchLease,
    super::batch_admission::Hold,
);

pub(super) fn collect_batches(
    scan: &mut MftScan,
    factory: Option<&dyn EvidenceReaderFactory>,
    requested: usize,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    profile: &mut PhaseRecorder,
    consume: impl FnMut(&MftBatch, &mut PhaseRecorder) -> Result<(), ParallelEnumError>,
) -> Result<(), ParallelEnumError> {
    let scope = factory.and_then(EvidenceReaderFactory::reader_scope);
    let window_bytes = scope.map_or_else(
        || source_kernel::resources::current_pool().available().bytes,
        |scope| scope.available_work_bytes(),
    );
    collect_batches_with_budget(
        scan,
        factory,
        requested,
        cancel,
        deadline_unix_ms,
        profile,
        window_bytes,
        consume,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_batches_with_budget(
    scan: &mut MftScan,
    factory: Option<&dyn EvidenceReaderFactory>,
    requested: usize,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    profile: &mut PhaseRecorder,
    window_bytes: u64,
    mut consume: impl FnMut(&MftBatch, &mut PhaseRecorder) -> Result<(), ParallelEnumError>,
) -> Result<(), ParallelEnumError> {
    let total = scan.total_records();
    let (admission, desired) = BatchAdmission::new(
        scan,
        factory,
        requested,
        window_bytes,
        cancel,
        deadline_unix_ms,
    )?;
    // Secure the head batch's full admission before opening optional readers.
    // Failed optional opens cannot consume its minimum completion space.
    let mut initial = admission.next()?;
    let mut extra = open_extra_readers(scan, factory, desired, cancel, profile)?;
    let workers = extra.len() + 1;
    profile.record_duration(Phase::MftReadParseWall, None, State::NotApplicable);
    profile.count(
        Phase::MftReadParseWall,
        Counters {
            mft_readers: Some(workers as u64),
            actual_chunk_records: Some(admission.chunk),
            ..Default::default()
        },
    );
    let pool = source_kernel::resources::current_pool();
    std::thread::scope(|scope| {
        // The same credit follows each batch from admission through send,
        // reorder and consumption. Do not stall the producers at one ready
        // batch while the consumer writes a transaction.
        let (sender, receiver) = bounded(admission.window.capacity());
        let mut handles = Vec::with_capacity(workers);
        for reader in std::iter::once(scan).chain(extra.iter_mut()) {
            let sender = sender.clone();
            let admission = &admission;
            let pool = pool.clone();
            let mut recorder = profile.fork();
            let initial = initial.take();
            let handle = std::thread::Builder::new()
                .name("mft-producer".into())
                .spawn_scoped(scope, move || {
                    let _scope = pool.enter();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        produce(reader, admission, &sender, &mut recorder, initial)
                    }))
                    .unwrap_or_else(|_| {
                        Err(ParallelEnumError::Filesystem(
                            "MFT producer panicked".into(),
                        ))
                    });
                    reader.release_buffer();
                    if let Err(error) = result {
                        admission.stop.store(true, Ordering::Release);
                        let _ = sender.send(Err(error));
                    }
                });
            match handle {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    admission.stop.store(true, Ordering::Release);
                    drop(receiver);
                    for handle in handles {
                        let _ = handle.join();
                    }
                    return Err(ParallelEnumError::Io(error));
                }
            }
        }
        drop(sender);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            consume_batches(&admission, &receiver, total, profile, &mut consume)
        }));
        // stop -> close -> join is required even for consumer panic/error.
        admission.stop.store(true, Ordering::Release);
        drop(receiver);
        for handle in handles {
            let _ = handle.join();
        }
        match result {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

fn produce(
    scan: &mut MftScan,
    admission: &BatchAdmission<'_>,
    sender: &Sender<BatchResult>,
    profile: &mut PhaseRecorder,
    mut initial: Option<Dispatch>,
) -> Result<(), ParallelEnumError> {
    loop {
        let Some((start, lease, cpu)) = initial
            .take()
            .map_or_else(|| admission.next(), |job| Ok(Some(job)))?
        else {
            break;
        };
        let started = profile.start();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            read_batch(scan, start, admission, profile)
        }))
        .unwrap_or_else(|_| {
            Err(ParallelEnumError::Filesystem(
                "MFT producer panicked".into(),
            ))
        });
        // Retain bytes even on read error/panic until raw buffers are released.
        scan.release_buffer();
        drop(cpu);
        record_result(profile, started, &result);
        let mut batch = result?;
        batch.lease = Some(lease);
        if admission.stop.load(Ordering::Acquire) {
            break;
        }
        if sender.send(Ok(batch)).is_err() {
            break;
        }
    }
    Ok(())
}

fn consume_batches(
    admission: &BatchAdmission<'_>,
    receiver: &Receiver<BatchResult>,
    total: u64,
    profile: &mut PhaseRecorder,
    consume: &mut impl FnMut(&MftBatch, &mut PhaseRecorder) -> Result<(), ParallelEnumError>,
) -> Result<(), ParallelEnumError> {
    let mut consumed = 0;
    while consumed < total {
        admission.check()?;
        match receiver.recv_timeout(RECHECK) {
            Ok(result) => {
                let batch = result?;
                admission
                    .window
                    .submit(batch)
                    .map_err(|_| ParallelEnumError::MftParams("invalid MFT batch".into()))?;
                profile.count(
                    Phase::MftReadParseWall,
                    Counters {
                        buffered_batches: Some(admission.window.outstanding() as u64),
                        buffered_bytes: Some(
                            admission.window.outstanding() as u64 * admission.bytes,
                        ),
                        ..Default::default()
                    },
                );
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => continue,
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                return Err(ParallelEnumError::Filesystem(
                    "MFT producers stopped before the final batch".into(),
                ))
            }
        }
        while let Some(batch) = admission.window.take_next() {
            admission.check()?;
            let started = profile.start();
            let result = consume(&batch, profile);
            profile.record(Phase::MftWriterWall, started, result_state(&result));
            result?;
            consumed += batch.scanned_records;
            // Drop only after consume; its bytes and sequence credit are one lease.
            drop(batch);
        }
    }
    admission.check()
}

fn open_extra_readers(
    scan: &MftScan,
    factory: Option<&dyn EvidenceReaderFactory>,
    requested: usize,
    cancel: &AtomicBool,
    profile: &mut PhaseRecorder,
) -> Result<Vec<MftScan>, ParallelEnumError> {
    let mut extra = Vec::new();
    for _ in 1..requested {
        let reader = match profile.measure(Phase::MftReaderOpen, || {
            scan.reopen(factory.expect("multiple readers require a factory"), cancel)
        }) {
            Ok(reader) => reader,
            Err(ParallelEnumError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => {
                break
            }
            Err(error) => return Err(error),
        };
        profile.count(
            Phase::MftReaderOpen,
            Counters {
                opens: 1,
                ..Default::default()
            },
        );
        extra.push(reader);
    }
    Ok(extra)
}

fn result_state<T>(result: &Result<T, ParallelEnumError>) -> State {
    match result {
        Ok(_) => State::Completed,
        Err(ParallelEnumError::Cancelled) => State::Cancelled,
        Err(_) => State::Failed,
    }
}

fn record_result(profile: &mut PhaseRecorder, started: Option<Instant>, result: &BatchResult) {
    profile.record(Phase::MftReadParseWall, started, result_state(result));
    profile.count(
        Phase::MftReadParseWall,
        Counters {
            buffered_batches: Some(u64::from(result.is_ok())),
            buffered_records: Some(
                result
                    .as_ref()
                    .map_or(0, |batch| batch.records.len() as u64),
            ),
            ..Default::default()
        },
    );
}

fn read_batch(
    scan: &mut MftScan,
    start: u64,
    admission: &BatchAdmission<'_>,
    profile: &mut PhaseRecorder,
) -> BatchResult {
    admission.check()?;
    let (records, scanned_records) = scan.read_chunk(start, profile)?;
    admission.check()?;
    Ok(MftBatch {
        start_record: start,
        scanned_records,
        logical_bytes: scanned_records * scan.record_size() as u64,
        records,
        lease: None,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/parallel_enum/parallel_scan.rs"]
mod tests;
