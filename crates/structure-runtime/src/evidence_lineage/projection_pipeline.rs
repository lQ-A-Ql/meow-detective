use std::{ops::Range, sync::atomic::AtomicBool};

use super::projection::measure_wall;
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

pub(super) struct PreparedPagePipeline {
    batches: Vec<PreparedProjectionBatch>,
    _retained_permits: Vec<ResourcePermit>,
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
    let available_for_plan = prefetched_permit.is_none().then(|| pool.available().bytes);
    let plan = plan_groups(
        verified,
        manifest,
        planning_lanes,
        available_for_plan,
        prefetched_end,
    )?;
    let mut usable_prefetched = usable_prefetched;
    let buffer_permit = reserve_pipeline_buffer(
        &pool,
        plan.slot_bytes,
        manifest.page_bytes,
        &mut usable_prefetched,
        prefetched_permit,
        cancel,
    )?;
    let binding = manifest.binding.execution_binding();
    let max_len = plan.ranges.iter().map(Range::len).max().unwrap_or(1);
    let lanes = if max_len == 1 {
        ComputeLanes::acquire_single(cancel)?
    } else if let Some(lanes) = ComputeLanes::try_acquire_worker(max_len, 0)? {
        lanes
    } else {
        ComputeLanes::acquire(max_len, 0, cancel)?
    };
    // The caller holds two page buffers and does not prefetch a second page
    // into them on the canonical path. Reuse only the spare after accounting
    // for the decoded page (including its snapshot membership and row overhead).
    let decoded_bytes = (0..verified.page().facts.len()).fold(0usize, |sum, index| {
        sum.saturating_add(estimate_fact_prepared_bytes(verified, index))
    }) as u64;
    let mut page_credit = manifest
        .page_bytes
        .saturating_mul(2)
        .saturating_sub(decoded_bytes.max(manifest.page_bytes));
    let mut batches = Vec::with_capacity(plan.ranges.len());
    let mut retained = Vec::with_capacity(plan.ranges.len());
    for range in plan.ranges {
        evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
        let batch = if let Some(batch) = usable_prefetched
            .take()
            .filter(|batch| batch.range() == range && batch.encoded_bytes() <= plan.slot_bytes)
        {
            batch
        } else {
            measure_wall("lineagePrepareGroup", || {
                prepare_batch(
                    verified,
                    &binding,
                    range,
                    plan.slot_bytes,
                    &lanes,
                    cancel,
                    deadline_unix_ms,
                )
            })?
        };
        // The reusable scratch permit covers preparation. Charge the retained batch
        // before reusing that scratch, without waiting while holding other groups.
        let bytes = batch.encoded_bytes().saturating_mul(2).saturating_add(
            std::mem::size_of::<PreparedProjectionBatch>() + std::mem::size_of::<ResourcePermit>(),
        ) as u64;
        let covered = page_credit.min(bytes);
        page_credit -= covered;
        if covered != bytes {
            retained.push(pool.try_acquire(
                Resources {
                    bytes: bytes - covered,
                    ..Default::default()
                },
                None,
            )?);
        }
        batches.push(batch);
    }
    drop(buffer_permit);
    Ok(PreparedPagePipeline {
        batches,
        _retained_permits: retained,
    })
}

fn reserve_pipeline_buffer(
    pool: &source_kernel::resources::ResourcePool,
    slot_bytes: usize,
    page_bytes: u64,
    usable_prefetched: &mut Option<PreparedProjectionBatch>,
    prefetched_permit: Option<ResourcePermit>,
    cancel: &AtomicBool,
) -> LineagePublicationResult<ResourcePermit> {
    let buffer_bytes = (slot_bytes as u64)
        .checked_mul(2)
        .ok_or(LineagePublicationError::Binding)?;
    let permit = match prefetched_permit {
        Some(permit) if buffer_bytes <= page_bytes => permit,
        other => {
            // Do not hold a speculative page allocation while waiting for the real one.
            drop(usable_prefetched.take());
            drop(other);
            pool.try_acquire(
                Resources {
                    bytes: buffer_bytes,
                    ..Default::default()
                },
                Some(cancel),
            )?
        }
    };
    Ok(permit)
}

impl PreparedPagePipeline {
    pub(super) fn publish<'connection>(
        &self,
        tx: &CaseWriteTx<'connection>,
        authority: &mut ProjectionExecutionAuthority<'_, 'connection>,
        evidence: Option<&SnapshotExecutionEvidence>,
        cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> LineagePublicationResult<()> {
        let repo = EvidenceLineageRepo::new(tx);
        for batch in &self.batches {
            evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
            repo.publish_prepared_projection_in_page(tx, batch, "system", evidence, authority)?;
        }
        Ok(())
    }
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
