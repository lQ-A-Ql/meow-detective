use std::{num::NonZeroUsize, sync::atomic::AtomicBool};

use rayon::prelude::*;
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;

use super::LineagePublicationResult;

pub(super) struct ComputeLanes {
    pool: ResourcePool,
    _base: Option<ResourcePermit>,
    extra: Vec<ResourcePermit>,
}

impl ComputeLanes {
    pub(super) fn acquire(
        max_items: usize,
        reserve_cpus: u64,
        cancel: &AtomicBool,
    ) -> LineagePublicationResult<Self> {
        let pool = current_pool();
        let base = pool.try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let extra = acquire_extra(&pool, max_items.saturating_sub(1), reserve_cpus)?;
        Ok(Self {
            pool,
            _base: Some(base),
            extra,
        })
    }

    pub(super) fn acquire_single(cancel: &AtomicBool) -> LineagePublicationResult<Self> {
        let pool = current_pool();
        let base = pool.try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            Some(cancel),
        )?;
        Ok(Self {
            pool,
            _base: Some(base),
            extra: Vec::new(),
        })
    }

    pub(super) fn try_acquire_worker(
        max_items: usize,
        reserve_cpus: u64,
    ) -> LineagePublicationResult<Option<Self>> {
        let pool = current_pool();
        if pool.limits().cpu <= 1 {
            return Ok(None);
        }
        let available = pool.available();
        if available.cpu <= reserve_cpus || available.workers <= reserve_cpus {
            return Ok(None);
        }
        let base = match pool.try_acquire(
            Resources {
                cpu: 1,
                workers: 1,
                ..Default::default()
            },
            None,
        ) {
            Ok(permit) => permit,
            Err(ResourceError::Busy) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let extra = acquire_extra(&pool, max_items.saturating_sub(1), reserve_cpus)?;
        Ok(Some(Self {
            pool,
            _base: Some(base),
            extra,
        }))
    }

    pub(super) fn extend_existing(
        max_items: usize,
        reserve_cpus: u64,
    ) -> LineagePublicationResult<Self> {
        let pool = current_pool();
        let extra = acquire_extra(&pool, max_items.saturating_sub(1), reserve_cpus)?;
        Ok(Self {
            pool,
            _base: None,
            extra,
        })
    }

    pub(super) fn lanes(&self) -> NonZeroUsize {
        NonZeroUsize::new(self.extra.len() + 1).expect("at least one compute lane")
    }

    pub(super) fn run<Input: Send, Output: Send>(
        &self,
        records: Vec<Input>,
        cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
        transform: impl Fn(Input) -> LineagePublicationResult<Output> + Sync,
    ) -> LineagePublicationResult<Vec<Output>> {
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let convert = |record| {
            evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
            transform(record)
        };
        let lanes = self.lanes().get();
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
        let completed = if lanes == 1 {
            batches
                .into_iter()
                .map(|batch| {
                    batch
                        .into_iter()
                        .map(&convert)
                        .collect::<LineagePublicationResult<Vec<_>>>()
                })
                .collect::<Vec<_>>()
        } else {
            let pool = &self.pool;
            batches
                .into_par_iter()
                .map(|batch| {
                    let _scope = pool.enter();
                    batch
                        .into_iter()
                        .map(&convert)
                        .collect::<LineagePublicationResult<Vec<_>>>()
                })
                .collect::<Vec<_>>()
        };
        completed
            .into_iter()
            .try_fold(Vec::new(), |mut ordered, result| {
                ordered.extend(result?);
                Ok(ordered)
            })
    }
}

fn acquire_extra(
    pool: &ResourcePool,
    max_extra: usize,
    reserve_cpus: u64,
) -> LineagePublicationResult<Vec<ResourcePermit>> {
    let available = pool.available();
    let budget = available
        .cpu
        .saturating_sub(reserve_cpus)
        .min(available.workers.saturating_sub(reserve_cpus)) as usize;
    let desired = max_extra.min(budget);
    let mut permits = Vec::with_capacity(desired);
    for _ in 0..desired {
        match pool.try_acquire(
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
    Ok(permits)
}

pub(super) fn prepare<Input: Send, Output: Send>(
    records: Vec<Input>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    transform: impl Fn(Input) -> LineagePublicationResult<Output> + Sync,
) -> LineagePublicationResult<Vec<Output>> {
    if records.is_empty() {
        return Ok(Vec::new());
    }
    let lanes = ComputeLanes::acquire(records.len(), 0, cancel)?;
    lanes.run(records, cancel, deadline_unix_ms, transform)
}
