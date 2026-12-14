use std::sync::atomic::AtomicBool;

use rayon::prelude::*;
use source_kernel::resource_budget::{current_pool, ResourceError, ResourcePermit, Resources};

use super::LineagePublicationResult;

pub(super) fn prepare<Input: Send, Output: Send>(
    records: Vec<Input>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    transform: impl Fn(Input) -> LineagePublicationResult<Output> + Sync,
) -> LineagePublicationResult<Vec<Output>> {
    if records.is_empty() {
        return Ok(Vec::new());
    }
    let pool = current_pool();
    let _caller = pool.acquire(
        Resources {
            cpu: 1,
            ..Default::default()
        },
        Some(cancel),
    )?;
    let mut permits = Vec::<ResourcePermit>::new();
    let available = pool.available();
    let desired = records
        .len()
        .min(available.cpu.min(available.workers) as usize + 1);
    for _ in 1..desired {
        match pool.acquire(
            Resources {
                cpu: 1,
                workers: 1,
                ..Default::default()
            },
            None,
        ) {
            Ok(permit) => permits.push(permit),
            Err(ResourceError::Busy) => break,
            Err(error) => return Err(error.into()),
        }
    }
    let convert = |record| {
        evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
        transform(record)
    };
    let lanes = permits.len() + 1;
    if lanes == 1 {
        return records.into_iter().map(convert).collect();
    }
    let chunk = records.len().div_ceil(lanes);
    let batches = records
        .into_iter()
        .fold(Vec::<Vec<_>>::new(), |mut chunks, record| {
            if chunks.last().is_none_or(|current| current.len() == chunk) {
                chunks.push(Vec::with_capacity(chunk));
            }
            chunks.last_mut().expect("batch was created").push(record);
            chunks
        });
    let completed = batches
        .into_par_iter()
        .map(|batch| {
            let _scope = pool.enter();
            batch
                .into_iter()
                .map(&convert)
                .collect::<LineagePublicationResult<Vec<_>>>()
        })
        .collect::<Vec<_>>();
    completed
        .into_iter()
        .try_fold(Vec::new(), |mut ordered, result| {
            ordered.extend(result?);
            Ok(ordered)
        })
}
