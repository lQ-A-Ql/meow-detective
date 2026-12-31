use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::{
    repositories::{
        ProjectionClaim, ProjectionExecutionAuthority, ProjectionPageCommit, ProjectionProgress,
        ProjectionSession, VerifiedLineagePage,
    },
    CaseWriteSession, CaseWriteTx,
};
use source_kernel::resources::{current_pool, ResourceError, ResourcePermit, Resources};

use super::super::{
    page_storage, pages::LineagePageCursor, projection_pipeline, recovery::RecoveredLineage,
    LineagePublicationError, LineagePublicationResult,
};
use super::{elapsed_ns, load_current_page, measure_wall, now_ms, ProjectionLease};

const MAX_COMMIT_FACTS: usize = 5_000;

#[allow(clippy::too_many_arguments)]
pub(in super::super) fn drain_canonical_batch(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    cursor: LineagePageCursor,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    limit: u32,
    write_window: Duration,
) -> LineagePublicationResult<(u32, Duration)> {
    let deadline = policy.deadline_unix_ms;
    let mut pages = prepare_pages(
        recovered,
        cursor,
        cancel,
        limit,
        deadline,
        |recovered, page| {
            Ok(recovered
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.prepare_page(page))
                .transpose()?)
        },
    )?;
    let mut claim = super::lease::claim_for_page(connection, recovered, lease)?;
    let mut snapshot = recovered
        .snapshot
        .as_mut()
        .map(|snapshot| snapshot.begin_batch());
    let mut written = 0;
    let mut written_facts = 0usize;
    let mut committed = None;
    let mut entered = None;
    measure_wall("lineageCommit", || {
        session.commit(connection, |session, tx| -> LineagePublicationResult<_> {
            let locked = Instant::now();
            entered = Some(locked);
            let mut authority = super::lease::with_authority(
                tx,
                &recovered.pages.manifest,
                lease,
                &mut claim,
                recovered.completed_pages,
                recovered.next.as_ref(),
                |claim, now| session.authority(tx, claim, now),
            )?;
            for (pipeline, membership, next, progress, facts, _page_memory) in &mut pages {
                evidence_core::reader::check_read_control(cancel, deadline)?;
                recovered.pages.native.store()?;
                let evidence = match (snapshot.as_mut(), membership) {
                    (Some(batch), Some(page)) => Some(batch.activate(page)?),
                    (None, None) => None,
                    _ => return Err(LineagePublicationError::Binding),
                };
                pipeline.publish(tx, &mut authority, evidence, cancel, deadline)?;
                written += 1;
                written_facts += *facts;
                committed = Some((next.take(), progress.clone()));
                if locked.elapsed() >= write_window.mul_f32(0.8) {
                    break;
                }
            }
            evidence_core::reader::check_read_control(cancel, deadline)?;
            recovered.pages.native.store()?;
            let progress = &committed
                .as_ref()
                .ok_or(LineagePublicationError::Binding)?
                .1;
            let checkpoint = complete_canonical_page(
                tx,
                authority,
                &claim,
                progress,
                recovered.pages.manifest.page_count,
                lease.duration_ms,
            )?;
            evidence_core::reader::check_read_control(cancel, deadline)?;
            Ok(checkpoint)
        })
    })?;
    let held = entered
        .expect("successful transaction entered its write scope")
        .elapsed();
    if let Some(snapshot) = snapshot {
        snapshot.committed();
    }
    let (next, progress) = committed.expect("successful transaction committed at least one page");
    recovered.claim = Some(claim);
    recovered.next = next;
    recovered.completed_pages = progress.completed_items;
    trace_batch_commit(written, written_facts, held);
    Ok((written, held))
}

pub(super) fn complete_canonical_page(
    tx: &CaseWriteTx<'_>,
    authority: ProjectionExecutionAuthority<'_, '_>,
    claim: &ProjectionClaim,
    progress: &ProjectionProgress,
    page_count: u64,
    lease_ms: u32,
) -> LineagePublicationResult<ProjectionPageCommit> {
    measure_wall("lineageCheckpointInTx", || {
        Ok(ProjectionPageCommit::Canonical(Box::new(
            authority.complete_page(tx, claim, progress, page_count, now_ms()?, lease_ms)?,
        )))
    })
}

fn trace_batch_commit(written: u32, written_facts: usize, held: Duration) {
    tracing::trace!(target: "meow_import_postprocess", stage = "lineageCommitBatch",
        pages = written, facts = written_facts, batches = 1_u32, elapsed_ns = elapsed_ns(held),
        "lineage projection batch committed");
}

type PreparedPage<S> = (
    projection_pipeline::PreparedPagePipeline,
    Option<S>,
    Option<LineagePageCursor>,
    ProjectionProgress,
    usize,
    Option<ResourcePermit>,
);

fn prepare_pages<S>(
    recovered: &mut RecoveredLineage,
    mut cursor: LineagePageCursor,
    cancel: &AtomicBool,
    limit: u32,
    deadline: Option<u64>,
    prepare_membership: impl Fn(
        &RecoveredLineage,
        &VerifiedLineagePage,
    ) -> LineagePublicationResult<Option<S>>,
) -> LineagePublicationResult<Vec<PreparedPage<S>>> {
    let start = Instant::now();
    let mut total_facts = 0usize;
    let mut pages = Vec::with_capacity(limit as usize);
    for offset in 0..limit {
        evidence_core::reader::check_read_control(cancel, deadline)?;
        let attempt = (|| -> LineagePublicationResult<_> {
            let (page, first, mut permit) = if offset == 0 {
                load_current_page(recovered, &cursor, cancel)?
            } else {
                let memory = current_pool().try_acquire(
                    Resources {
                        bytes: recovered.pages.manifest.page_bytes.saturating_mul(2),
                        ..Resources::default()
                    },
                    None,
                )?;
                let page = page_storage::read_page(
                    recovered.pages.native.store()?,
                    &recovered.pages.manifest,
                    &recovered.pages.binding_blake3,
                    &cursor,
                    cancel,
                )?;
                (page, None, Some(memory))
            };
            let facts = page.page().facts.len();
            if offset != 0 && total_facts.saturating_add(facts) > MAX_COMMIT_FACTS {
                return Ok(None);
            }
            let next = page.page().previous.clone();
            let progress = ProjectionProgress {
                completed_items: recovered
                    .completed_pages
                    .checked_add(u64::from(offset) + 1)
                    .ok_or(LineagePublicationError::Binding)?,
                cursor: next.as_ref().map(serde_json::to_string).transpose()?,
            };
            let pipeline = projection_pipeline::prepare_page_pipeline(
                &page,
                &recovered.pages.manifest,
                first,
                if offset == 0 { permit.take() } else { None },
                cancel,
                deadline,
            )?;
            let membership = prepare_membership(recovered, &page)?;
            Ok(Some((pipeline, membership, next, progress, facts, permit)))
        })();
        let page = match attempt {
            Ok(Some(page)) => page,
            Ok(None) | Err(LineagePublicationError::Resource(ResourceError::Busy))
                if offset != 0 =>
            {
                break
            }
            Ok(None) => return Err(LineagePublicationError::Binding),
            Err(error) => return Err(error),
        };
        total_facts = total_facts.saturating_add(page.4);
        let next = page.2.clone();
        pages.push(page);
        match next {
            Some(next) if total_facts < MAX_COMMIT_FACTS => cursor = next,
            _ => break,
        }
    }
    tracing::trace!(target: "meow_import_postprocess", stage = "lineagePagePreparation",
        elapsed_ns = elapsed_ns(start.elapsed()), pages = pages.len(), facts = total_facts,
        investigation = false, "lineage projection batch input and preparation");
    Ok(pages)
}
