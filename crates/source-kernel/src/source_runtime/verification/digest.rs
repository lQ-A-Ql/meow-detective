use std::{
    io::{self, Read},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};

use domain::structure::ReadDemand;
use sha2::{Digest, Sha256};

use crate::source_runtime::{range_view::VerifiedView, work_admission::global_admission};

const BUFFER_BYTES: usize = 1024 * 1024;
type ReadBuffer = io::Result<(Vec<u8>, usize)>;

pub(super) fn buffer_bytes(demand: &ReadDemand) -> u64 {
    if pipelined(demand) {
        2 * BUFFER_BYTES as u64
    } else {
        serial_buffer_bytes(demand) as u64
    }
}

fn serial_buffer_bytes(demand: &ReadDemand) -> usize {
    demand.ranges.covered_bytes().min(BUFFER_BYTES as u64) as usize
}

fn pipelined(demand: &ReadDemand) -> bool {
    let limits = crate::resource_budget::current_pool().limits();
    limits.cpu > 1 && limits.workers > 0 && demand.ranges.covered_bytes() > BUFFER_BYTES as u64
}

pub(super) fn read_digest(
    view: &mut VerifiedView<'_>,
    demand: &ReadDemand,
    cancel: &AtomicBool,
    counter: &AtomicU64,
) -> io::Result<(String, u64)> {
    let pool = crate::resource_budget::current_pool();
    if !pipelined(demand) {
        return serial(view, demand, cancel, counter);
    }
    let worker_permit = match pool.try_acquire(
        crate::resource_budget::Resources {
            workers: 1,
            ..Default::default()
        },
        None,
    ) {
        Ok(permit) => permit,
        Err(crate::resource_budget::ResourceError::Busy) => {
            return serial(view, demand, cancel, counter);
        }
        Err(error) => return Err(error.into_io()),
    };
    std::thread::scope(|scope| {
        let (ready, completed) = mpsc::sync_channel(1);
        let (recycle, available) = mpsc::sync_channel(2);
        recycle
            .send(vec![0; BUFFER_BYTES])
            .expect("buffer receiver exists");
        recycle
            .send(vec![0; BUFFER_BYTES])
            .expect("buffer receiver exists");
        let worker = std::thread::Builder::new()
            .name("evidence-verification-read".into())
            .spawn_scoped(scope, move || {
                let _worker = worker_permit;
                let _resources = pool.enter();
                produce(view, ready, available);
            })?;
        let result = consume(completed, recycle, demand, cancel, counter);
        worker
            .join()
            .unwrap_or_else(|reason| std::panic::resume_unwind(reason));
        result
    })
}

fn produce(
    view: &mut VerifiedView<'_>,
    ready: SyncSender<ReadBuffer>,
    available: Receiver<Vec<u8>>,
) {
    while let Ok(mut bytes) = available.recv() {
        match view.read(&mut bytes) {
            Ok(0) => break,
            Ok(count) => {
                if ready.send(Ok((bytes, count))).is_err() {
                    break;
                }
            }
            Err(error) => {
                let _ = ready.send(Err(error));
                break;
            }
        }
    }
}

fn consume(
    completed: Receiver<ReadBuffer>,
    recycle: SyncSender<Vec<u8>>,
    demand: &ReadDemand,
    cancel: &AtomicBool,
    counter: &AtomicU64,
) -> io::Result<(String, u64)> {
    let mut digest = Sha256::new();
    let mut count_total = 0;
    for result in completed {
        let (bytes, count) = result?;
        update(&mut digest, &bytes[..count], demand, cancel, counter)?;
        count_total += count as u64;
        // The producer can finish at EOF before the final buffer returns.
        let _ = recycle.send(bytes);
    }
    Ok((hex::encode(digest.finalize()), count_total))
}

fn serial(
    view: &mut VerifiedView<'_>,
    demand: &ReadDemand,
    cancel: &AtomicBool,
    counter: &AtomicU64,
) -> io::Result<(String, u64)> {
    let mut digest = Sha256::new();
    let mut count_total = 0;
    let mut bytes = vec![0; serial_buffer_bytes(demand)];
    loop {
        let count = view.read(&mut bytes)?;
        if count == 0 {
            break;
        }
        update(&mut digest, &bytes[..count], demand, cancel, counter)?;
        count_total += count as u64;
    }
    Ok((hex::encode(digest.finalize()), count_total))
}

fn update(
    digest: &mut Sha256,
    bytes: &[u8],
    demand: &ReadDemand,
    cancel: &AtomicBool,
    counter: &AtomicU64,
) -> io::Result<()> {
    let _cpu = global_admission().acquire(demand.priority, cancel, demand.deadline_unix_ms)?;
    counter.fetch_add(bytes.len() as u64, Ordering::AcqRel);
    digest.update(bytes);
    Ok(())
}
