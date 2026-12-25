use std::sync::atomic::AtomicBool;

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::{ProjectionProgress, ProjectionSession};
use persistence_sqlite::CaseWriteSession;

use super::super::RecoveredLineage;
use super::{
    elapsed_ns, load_current_page, measure_wall, now_ms, page_error, ProjectionLease, LEASE_MS,
};
use super::{LineagePublicationError, LineagePublicationResult};

pub(super) fn drain_investigation_page(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    cursor: &super::super::pages::LineagePageCursor,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
) -> LineagePublicationResult<()> {
    evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
    let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
    let load_started = profile.then(std::time::Instant::now);
    let (verified, prefetched_batch, prefetched_permit) =
        load_current_page(recovered, cursor, cancel)?;
    let load_elapsed = load_started.map(|at| at.elapsed());
    let next = verified.page().previous.clone();
    let completed = recovered
        .completed_pages
        .checked_add(1)
        .ok_or(LineagePublicationError::Binding)?;
    let progress = ProjectionProgress {
        completed_items: completed,
        cursor: next.as_ref().map(serde_json::to_string).transpose()?,
    };
    drop(prefetched_batch);
    drop(prefetched_permit);
    let next_page = next
        .as_ref()
        .map(|cursor| {
            super::super::page_prefetch::PagePrefetch::start(
                recovered.pages.native.store()?,
                &recovered.pages.manifest,
                &recovered.pages.binding_blake3,
                cursor,
                false,
                cancel,
                policy.deadline_unix_ms,
            )
        })
        .transpose()?
        .flatten();
    // Resource admission can defer this page. Keep a new intent recoverable
    // until the page has enough resources to reach the publication boundary.
    let mut claim = super::lease::claim_for_page(connection, recovered, lease)?;
    if let Some(load) = load_elapsed {
        tracing::trace!(
            target: "meow_import_postprocess",
            stage = "lineagePagePreparation",
            elapsed_ns = elapsed_ns(load),
            pages = 1_u64,
            facts = verified.page().facts.len(),
            investigation = recovered.investigation,
            "lineage projection page input and preparation"
        );
    }
    measure_wall("lineageCommit", || {
        session.commit(connection, |session, tx| -> LineagePublicationResult<_> {
            recovered.pages.native.store()?;
            let mut writer = super::lease::with_authority(
                tx,
                &recovered.pages.manifest,
                lease,
                &mut claim,
                recovered.completed_pages,
                recovered.next.as_ref(),
                |claim, now| session.begin_investigation(tx, claim, now),
            )?;
            for fact in verified.page().facts.iter().rev() {
                super::super::topology_projection::project(tx, fact)?;
                writer
                    .project_analysis(&fact.version.definition().subject)
                    .map_err(page_error)?;
            }
            let committed = measure_wall(
                "lineageCheckpointInTx",
                || -> LineagePublicationResult<_> {
                    Ok(session.complete_investigation(
                        writer,
                        &progress,
                        recovered.pages.manifest.page_count,
                        now_ms()?,
                        LEASE_MS,
                    )?)
                },
            )?;
            evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
            recovered.pages.native.store()?;
            Ok(committed)
        })
    })?;
    recovered.claim = Some(claim);
    recovered.prefetch = next_page;
    recovered.next = next;
    recovered.completed_pages = completed;
    Ok(())
}
