use std::{
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ExecutionBinding;
use persistence_sqlite::repositories::PreparedProjectionBatch;
use persistence_sqlite::repositories::ProjectionExecutionAuthority;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;
use persistence_sqlite::repositories::VerifiedLineagePage;
use persistence_sqlite::CaseWriteTx;
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;

use super::{
    pages::LineageManifest, record_batch::ComputeLanes, LineagePublicationError,
    LineagePublicationResult,
};

const MAX_SLOT_BYTES: usize = 512 * 1024;
const MIN_SLOT_BYTES: usize = 4 * 1024;
const ROWS_PER_LANE: usize = 16;
const MAX_GROUP_ROWS: usize = 64;

pub(super) struct GroupPlan {
    pub ranges: Vec<Range<usize>>,
    pub slot_bytes: usize,
}

enum PageCompute {
    Done,
    Inline(ComputeLanes),
    Pipelined(ComputeLanes),
}

pub(super) struct PreparedPagePipeline {
    binding: ExecutionBinding,
    first_batch: PreparedProjectionBatch,
    remaining_ranges: Vec<Range<usize>>,
    slot_bytes: usize,
    compute: PageCompute,
    _buffer_permit: ResourcePermit,
}

pub(super) fn plan_groups(
    verified: &VerifiedLineagePage,
    manifest: &LineageManifest,
    lanes: usize,
    available_bytes: Option<u64>,
    prefetched_first_end: Option<usize>,
) -> LineagePublicationResult<GroupPlan> {
    let facts = &verified.page().facts;
    let total = facts.len();
    if total == 0 {
        return Err(LineagePublicationError::Binding);
    }
    let estimates = (0..total)
        .map(|position| estimate_fact_prepared_bytes(verified, total - 1 - position))
        .collect::<Vec<_>>();
    let max_single = estimates.iter().copied().max().unwrap_or(MIN_SLOT_BYTES);
    let page_half = usize::try_from(manifest.page_bytes / 2)
        .unwrap_or(MAX_SLOT_BYTES)
        .min(MAX_SLOT_BYTES);
    let target = match available_bytes {
        Some(avail) => {
            let half_avail = usize::try_from(avail / 2).unwrap_or(MAX_SLOT_BYTES);
            page_half.min(half_avail)
        }
        None => page_half,
    };
    let slot_bytes = target.max(max_single).max(MIN_SLOT_BYTES);
    let lane_rows = lanes
        .saturating_mul(ROWS_PER_LANE)
        .clamp(ROWS_PER_LANE, MAX_GROUP_ROWS);
    let max_rows = (manifest.page_rows as usize).clamp(1, lane_rows);
    let mut ranges = Vec::new();
    let mut start = 0usize;
    if let Some(end) = prefetched_first_end.filter(|&end| end > 0 && end <= total) {
        ranges.push(0..end);
        start = end;
    }
    while start < total {
        let mut end = start;
        let mut bytes = 0usize;
        while end < total && (end - start) < max_rows {
            let next_bytes = estimates[end];
            if end > start && bytes.saturating_add(next_bytes) > slot_bytes {
                break;
            }
            bytes = bytes.saturating_add(next_bytes);
            end += 1;
        }
        ranges.push(start..end);
        start = end;
    }
    Ok(GroupPlan { ranges, slot_bytes })
}

pub(super) fn prepare_batch(
    verified: &VerifiedLineagePage,
    binding: &ExecutionBinding,
    range: Range<usize>,
    slot_bytes: usize,
    lanes: &ComputeLanes,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> LineagePublicationResult<PreparedProjectionBatch> {
    PreparedProjectionBatch::prepare_with(verified, binding, range, slot_bytes, |slice, encode| {
        lanes.run(slice, cancel, deadline_unix_ms, |fact| Ok(encode(fact)?))
    })
}

pub(super) fn prepare_prefetched_first_batch(
    verified: &VerifiedLineagePage,
    manifest: &LineageManifest,
    lanes: &ComputeLanes,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> LineagePublicationResult<Option<PreparedProjectionBatch>> {
    let planning_lanes = current_pool().limits().cpu.clamp(1, 8) as usize;
    let plan = plan_groups(verified, manifest, planning_lanes, None, None)?;
    let two_slots = (plan.slot_bytes as u64)
        .checked_mul(2)
        .ok_or(LineagePublicationError::Binding)?;
    if two_slots > manifest.page_bytes {
        return Ok(None);
    }
    let binding = manifest.binding.execution_binding();
    let batch = prepare_batch(
        verified,
        &binding,
        plan.ranges[0].clone(),
        plan.slot_bytes,
        lanes,
        cancel,
        deadline_unix_ms,
    )?;
    Ok(Some(batch))
}

pub(super) fn prepare_page_pipeline(
    verified: &VerifiedLineagePage,
    manifest: &LineageManifest,
    prefetched_batch: Option<PreparedProjectionBatch>,
    prefetched_permit: Option<ResourcePermit>,
    has_next: bool,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> LineagePublicationResult<PreparedPagePipeline> {
    let pool = current_pool();
    let planning_lanes = pool.limits().cpu.clamp(1, 8) as usize;
    let usable_prefetched = prefetched_batch.filter(|batch| {
        batch.cursor() == verified.cursor()
            && batch.range().start == 0
            && batch.range().end <= verified.page().facts.len()
    });
    let prefetched_end = usable_prefetched.as_ref().map(|batch| batch.range().end);
    let available_for_plan = if prefetched_permit.is_some() {
        None
    } else {
        Some(pool.available().bytes)
    };
    let plan = plan_groups(
        verified,
        manifest,
        planning_lanes,
        available_for_plan,
        prefetched_end,
    )?;
    let buffer_bytes = (plan.slot_bytes as u64)
        .checked_mul(2)
        .ok_or(LineagePublicationError::Binding)?;
    let buffer_permit = match prefetched_permit {
        Some(permit) if buffer_bytes <= manifest.page_bytes => permit,
        other => {
            drop(other);
            pool.acquire(
                Resources {
                    bytes: buffer_bytes,
                    ..Default::default()
                },
                Some(cancel),
            )?
        }
    };
    let binding = manifest.binding.execution_binding();
    let first_range = plan.ranges[0].clone();
    let first_batch = match usable_prefetched
        .filter(|batch| batch.range() == first_range && batch.encoded_bytes() <= plan.slot_bytes)
    {
        Some(batch) => batch,
        None => {
            let init_lanes = ComputeLanes::acquire(first_range.len(), 0, cancel)?;
            prepare_batch(
                verified,
                &binding,
                first_range,
                plan.slot_bytes,
                &init_lanes,
                cancel,
                deadline_unix_ms,
            )?
        }
    };
    let remaining_ranges = plan.ranges[1..].to_vec();
    let compute = if remaining_ranges.is_empty() {
        PageCompute::Done
    } else {
        let max_len = remaining_ranges.iter().map(Range::len).max().unwrap_or(1);
        let reserve = u64::from(has_next);
        match ComputeLanes::try_acquire_worker(max_len, reserve)? {
            Some(lanes) => PageCompute::Pipelined(lanes),
            None => PageCompute::Inline(ComputeLanes::acquire_single(cancel)?),
        }
    };
    Ok(PreparedPagePipeline {
        binding,
        first_batch,
        remaining_ranges,
        slot_bytes: plan.slot_bytes,
        compute,
        _buffer_permit: buffer_permit,
    })
}

impl PreparedPagePipeline {
    pub(super) fn publish<'connection>(
        self,
        tx: &CaseWriteTx<'connection>,
        authority: &mut ProjectionExecutionAuthority<'_, 'connection>,
        verified: &VerifiedLineagePage,
        evidence: Option<&SnapshotExecutionEvidence>,
        cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> LineagePublicationResult<()> {
        let Self {
            binding,
            first_batch,
            remaining_ranges,
            slot_bytes,
            compute,
            _buffer_permit,
        } = self;
        match compute {
            PageCompute::Done => {
                EvidenceLineageRepo::new(tx).publish_prepared_projection_batch_in_transaction(
                    tx,
                    &first_batch,
                    "system",
                    evidence,
                    authority,
                )?;
                Ok(())
            }
            PageCompute::Inline(lanes) => publish_inline(
                tx,
                authority,
                verified,
                &binding,
                first_batch,
                &remaining_ranges,
                slot_bytes,
                &lanes,
                evidence,
                cancel,
                deadline_unix_ms,
            ),
            PageCompute::Pipelined(lanes) => publish_pipelined(
                tx,
                authority,
                verified,
                &binding,
                first_batch,
                &remaining_ranges,
                slot_bytes,
                &lanes,
                evidence,
                cancel,
                deadline_unix_ms,
            ),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn publish_inline<'connection>(
    tx: &CaseWriteTx<'connection>,
    authority: &mut ProjectionExecutionAuthority<'_, 'connection>,
    verified: &VerifiedLineagePage,
    binding: &ExecutionBinding,
    first_batch: PreparedProjectionBatch,
    remaining_ranges: &[Range<usize>],
    slot_bytes: usize,
    lanes: &ComputeLanes,
    evidence: Option<&SnapshotExecutionEvidence>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> LineagePublicationResult<()> {
    let repo = EvidenceLineageRepo::new(tx);
    repo.publish_prepared_projection_batch_in_transaction(
        tx,
        &first_batch,
        "system",
        evidence,
        authority,
    )?;
    drop(first_batch);
    for range in remaining_ranges {
        evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
        let batch = prepare_batch(
            verified,
            binding,
            range.clone(),
            slot_bytes,
            lanes,
            cancel,
            deadline_unix_ms,
        )?;
        repo.publish_prepared_projection_batch_in_transaction(
            tx, &batch, "system", evidence, authority,
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn publish_pipelined<'connection>(
    tx: &CaseWriteTx<'connection>,
    authority: &mut ProjectionExecutionAuthority<'_, 'connection>,
    verified: &VerifiedLineagePage,
    binding: &ExecutionBinding,
    first_batch: PreparedProjectionBatch,
    remaining_ranges: &[Range<usize>],
    slot_bytes: usize,
    lanes: &ComputeLanes,
    evidence: Option<&SnapshotExecutionEvidence>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> LineagePublicationResult<()> {
    let stop = AtomicBool::new(false);
    let (sender, receiver) =
        std::sync::mpsc::sync_channel::<LineagePublicationResult<PreparedProjectionBatch>>(0);
    let pool = current_pool();
    std::thread::scope(|scope| {
        let stop_ref = &stop;
        let worker_pool = pool.clone();
        scope.spawn(move || {
            let _scope = worker_pool.enter();
            for range in remaining_ranges {
                if stop_ref.load(Ordering::Acquire) {
                    break;
                }
                let prepared =
                    match evidence_core::reader::check_read_control(cancel, deadline_unix_ms) {
                        Ok(()) => prepare_batch(
                            verified,
                            binding,
                            range.clone(),
                            slot_bytes,
                            lanes,
                            cancel,
                            deadline_unix_ms,
                        ),
                        Err(error) => Err(error.into()),
                    };
                let failed = prepared.is_err();
                if sender.send(prepared).is_err() || failed {
                    break;
                }
            }
        });
        let write_result = (|| -> LineagePublicationResult<()> {
            let repo = EvidenceLineageRepo::new(tx);
            let mut current = first_batch;
            for _ in 0..remaining_ranges.len() {
                repo.publish_prepared_projection_batch_in_transaction(
                    tx, &current, "system", evidence, authority,
                )?;
                drop(current);
                evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
                current = match receiver.recv() {
                    Ok(next) => next?,
                    Err(_) => return Err(LineagePublicationError::Binding),
                };
            }
            repo.publish_prepared_projection_batch_in_transaction(
                tx, &current, "system", evidence, authority,
            )?;
            Ok(())
        })();
        if write_result.is_err() {
            stop.store(true, Ordering::Release);
        }
        drop(receiver);
        write_result
    })
}

fn estimate_fact_prepared_bytes(verified: &VerifiedLineagePage, fact_index: usize) -> usize {
    let raw = verified.fact_byte_len(fact_index).unwrap_or(512);
    let def = verified.page().facts[fact_index].version.definition();
    let group_members: usize = def
        .support_groups
        .iter()
        .map(|group| group.members().len())
        .sum();
    let support_entries = def
        .fixed_inputs
        .len()
        .saturating_add(def.support_groups.len())
        .saturating_add(group_members);
    raw.saturating_mul(2)
        .saturating_add(2048)
        .saturating_add(support_entries.saturating_mul(2048))
}

#[cfg(test)]
#[path = "../../tests/unit/projection_pipeline.rs"]
mod tests;
