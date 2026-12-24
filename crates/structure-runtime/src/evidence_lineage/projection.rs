use std::{sync::atomic::AtomicBool, time::Duration};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ProjectionClaim;
use persistence_sqlite::repositories::ProjectionProgress;
use persistence_sqlite::repositories::ProjectionSession;
use persistence_sqlite::repositories::ProjectionState;
use persistence_sqlite::repositories::VerifiedLineagePage;
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use super::{
    manifest::{self, LineageCheckpoint},
    page_storage,
    pages::LineageManifest,
    recovery::RecoveredLineage,
    LineagePublicationError, LineagePublicationResult, PreparedLineage,
};

mod canonical_batch;
mod lease;
use lease::claim;
mod archive;
pub(super) use archive::{ArchiveBuild, ArchiveFinalization};
pub(super) use canonical_batch::drain_canonical_batch;

pub(super) const LEASE_MS: u32 = 300_000;
const MAX_COMMIT_PAGES: u32 = 16;
const WRITE_WINDOW: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(super) enum DrainWindow {
    Pages(Option<u32>),
    SchedulerTurn(Duration, bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineageDrainReport {
    pub checkpoint: LineageCheckpoint,
    pub completed_pages: u64,
    pub page_count: u64,
    pub fact_count: u64,
    pub complete: bool,
}

pub(super) struct ProjectionLease<'a> {
    pub(super) checkpoint: &'a LineageCheckpoint,
    pub(super) owner: &'a str,
}

impl PreparedLineage {
    pub fn into_projection(self) -> LineagePublicationResult<RecoveredLineage> {
        let next = self.pages.manifest.last_page.clone();
        let binding = page_storage::binding_digest(&self.pages.manifest.binding)?;

        let snapshot = self
            .snapshot
            .map(|evidence| evidence.seal_lineage_projection(binding, next.clone()))
            .transpose()?;
        Ok(RecoveredLineage {
            archive: None,
            archive_finalization: None,
            pages: super::page_writer::SealedPages {
                identity: self.pages.identity,
                native: self.pages.native,
                manifest: self.pages.manifest,
                _permit: self.pages._permit,
            },
            snapshot,
            next,
            completed_pages: 0,
            scheduler_batch_pages: None,
            claim: None,
            investigation: false,

            prefetch: None,
        })
    }
}

impl RecoveredLineage {
    pub(crate) fn binding(&self) -> &super::LineageBinding {
        &self.pages.manifest.binding
    }

    pub(crate) fn into_investigation(mut self) -> Option<Self> {
        if self.investigation
            || self.next.is_some()
            || !manifest::has_investigation(&self.pages.manifest)
        {
            return None;
        }
        self.next = self.pages.manifest.last_page.clone();
        self.completed_pages = 0;
        self.claim = None;
        self.snapshot = None;
        self.investigation = true;
        self.prefetch = None;
        Some(self)
    }

    pub(crate) fn is_investigation(&self) -> bool {
        self.investigation
    }

    pub(crate) fn completed_page_count(&self) -> u64 {
        self.completed_pages
    }

    pub(crate) fn archive_registration_ready(&self) -> bool {
        self.archive_finalization
            .as_ref()
            .is_some_and(ArchiveFinalization::is_prepared)
    }

    pub(crate) fn drain_scheduler_turn(
        &mut self,
        connection: &mut CaseWriteSession,
        projection_owner: &str,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
        session: &mut ProjectionSession,
        namespace_writer_outstanding: bool,
    ) -> LineagePublicationResult<LineageDrainReport> {
        drain_with_window(
            connection,
            self,
            projection_owner,
            policy,
            cancel,
            DrainWindow::SchedulerTurn(WRITE_WINDOW, namespace_writer_outstanding),
            session,
        )
    }
}

pub fn drain(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    projection_owner: &str,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    page_budget: Option<u32>,
) -> LineagePublicationResult<LineageDrainReport> {
    let mut session = ProjectionSession::new(
        connection,
        &recovered.pages.manifest.binding.owner.key.case_id,
        policy.active_work_items as usize,
        policy.page_bytes as usize,
    )?;
    drain_in_session(
        connection,
        recovered,
        projection_owner,
        policy,
        cancel,
        page_budget,
        &mut session,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn drain_in_session(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    projection_owner: &str,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    page_budget: Option<u32>,
    session: &mut ProjectionSession,
) -> LineagePublicationResult<LineageDrainReport> {
    drain_with_window(
        connection,
        recovered,
        projection_owner,
        policy,
        cancel,
        DrainWindow::Pages(page_budget),
        session,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn drain_with_window(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    projection_owner: &str,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    window: DrainWindow,
    session: &mut ProjectionSession,
) -> LineagePublicationResult<LineageDrainReport> {
    let (page_budget, one_turn, write_window, namespace_writer_outstanding) = match window {
        DrainWindow::Pages(budget) => (budget, false, WRITE_WINDOW, false),
        DrainWindow::SchedulerTurn(duration, namespace_writer_outstanding) => {
            (None, true, duration, namespace_writer_outstanding)
        }
    };
    if connection.in_transaction() || page_budget == Some(0) {
        return Err(LineagePublicationError::Binding);
    }
    recovered.pages.manifest.require_policy(policy)?;
    let investigation = recovered.investigation;
    let projection = if investigation {
        manifest::INVESTIGATION
    } else {
        manifest::PROJECTION
    };
    let checkpoint = recovered.pages.identity.checkpoint(projection)?;
    if recovered.next.is_none() && recovered.claim.is_none() {
        claim(connection, recovered, &checkpoint, projection_owner)?;
    }
    let lease = ProjectionLease {
        checkpoint: &checkpoint,
        owner: projection_owner,
    };
    if recovered.next.is_some() && archive::uses_archive(recovered) {
        if investigation {
            archive::investigate(connection, recovered, &lease, policy, cancel, session)?;
        } else {
            let limit = if one_turn {
                let remaining = recovered
                    .pages
                    .manifest
                    .page_count
                    .saturating_sub(recovered.completed_pages);
                if remaining == 0 {
                    return Err(LineagePublicationError::Binding);
                }
                let limit = archive_turn_limit(
                    remaining,
                    recovered.archive_registration_ready(),
                    namespace_writer_outstanding,
                );
                if limit == 0 {
                    return Ok(report(recovered, checkpoint));
                }
                Some(limit)
            } else {
                page_budget
            };
            archive::advance(
                connection,
                recovered,
                &lease,
                policy,
                cancel,
                session,
                limit,
                namespace_writer_outstanding,
            )?;
        }
        return Ok(report(recovered, checkpoint));
    }
    let mut published = 0u32;
    let mut target_pages = if one_turn {
        recovered.scheduler_batch_pages.unwrap_or(2)
    } else {
        2
    };
    while let Some(cursor) = recovered.next.clone() {
        if page_budget.is_some_and(|limit| published >= limit) {
            break;
        }
        if investigation {
            drain_investigation_page(
                connection, recovered, &cursor, &lease, policy, cancel, session,
            )?;
            published += 1;
        } else {
            if one_turn {
                queue_canonical_page(recovered, &cursor, cancel, policy.deadline_unix_ms)?;
            }
            let limit = page_budget.map_or(target_pages, |n| target_pages.min(n - published));
            let (count, held) = drain_canonical_batch(
                connection,
                recovered,
                cursor,
                &lease,
                policy,
                cancel,
                session,
                limit,
                write_window,
            )?;
            published += count;
            // Leave room for checkpoint, validation and COMMIT. A single sealed
            // page remains the irreducible unit when one page exceeds the target.
            target_pages = next_batch_page_limit(held, count, write_window);
            if one_turn {
                recovered.scheduler_batch_pages = Some(target_pages);
            }
        }
        if one_turn {
            // A coordinator turn may advance multiple canonical pages, but
            // never starts a second write transaction before yielding.
            break;
        }
    }
    Ok(report(recovered, checkpoint))
}

// The last page performs registration; earlier pages only build the private archive.
pub(super) fn archive_turn_limit(remaining: u64, prepared: bool, namespace_writer: bool) -> u32 {
    if prepared && namespace_writer {
        0
    } else {
        remaining.min(u64::from(MAX_COMMIT_PAGES)) as u32
    }
}

fn next_batch_page_limit(held: Duration, count: u32, write_window: Duration) -> u32 {
    let per_page = (held / count).max(Duration::from_micros(1));
    (write_window.mul_f32(0.8).as_micros() / per_page.as_micros())
        .clamp(1, u128::from(MAX_COMMIT_PAGES)) as u32
}

fn queue_canonical_page(
    recovered: &mut RecoveredLineage,
    cursor: &super::pages::LineagePageCursor,
    cancel: &AtomicBool,
    deadline: Option<u64>,
) -> LineagePublicationResult<()> {
    evidence_core::reader::check_read_control(cancel, deadline)?;
    if recovered.prefetch.is_none() {
        recovered.prefetch = super::page_prefetch::PagePrefetch::start(
            recovered.pages.native.store()?,
            &recovered.pages.manifest,
            cursor,
            true,
            cancel,
            deadline,
        )?;
    }
    if recovered
        .prefetch
        .as_ref()
        .is_some_and(|pending| !pending.is_ready())
    {
        return Err(LineagePublicationError::PrefetchPending);
    }
    Ok(())
}

type LoadedPage = (
    VerifiedLineagePage,
    Option<persistence_sqlite::repositories::PreparedProjectionBatch>,
    Option<source_kernel::resources::ResourcePermit>,
);

fn load_current_page(
    recovered: &mut RecoveredLineage,
    cursor: &super::pages::LineagePageCursor,
    cancel: &AtomicBool,
) -> LineagePublicationResult<LoadedPage> {
    match recovered.prefetch.take() {
        Some(pending) => {
            let ready = pending.finish(cursor, cancel)?;
            Ok((ready.page, ready.first_batch, Some(ready.permit)))
        }
        None => Ok((
            page_storage::read_page(
                recovered.pages.native.store()?,
                &recovered.pages.manifest,
                cursor,
                cancel,
            )?,
            None,
            None,
        )),
    }
}

fn drain_investigation_page(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    cursor: &super::pages::LineagePageCursor,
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
            super::page_prefetch::PagePrefetch::start(
                recovered.pages.native.store()?,
                &recovered.pages.manifest,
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
    let mut claim = lease::claim_for_page(connection, recovered, lease)?;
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
            let mut writer = lease::with_authority(
                tx,
                &recovered.pages.manifest,
                lease,
                &mut claim,
                recovered.completed_pages,
                recovered.next.as_ref(),
                |claim, now| session.begin_investigation(tx, claim, now),
            )?;
            for fact in verified.page().facts.iter().rev() {
                super::topology_projection::project(tx, fact)?;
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

fn elapsed_ns(duration: std::time::Duration) -> u64 {
    duration.as_nanos().try_into().unwrap_or(u64::MAX)
}

pub(super) fn measure_wall<T, E>(
    stage: &'static str,
    operation: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    if !tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE) {
        return operation();
    }
    let start = std::time::Instant::now();
    let result = operation();
    tracing::trace!(
        target: "meow_import_postprocess",
        stage,
        succeeded = result.is_ok(),
        elapsed_ns = elapsed_ns(start.elapsed()),
        "lineage substage finished"
    );
    result
}

fn page_error(
    error: persistence_sqlite::repositories::LineageRepoError,
) -> LineagePublicationError {
    use persistence_sqlite::repositories::LineageRepoError;
    match error {
        LineageRepoError::Database(error) => LineagePublicationError::Database(error),
        error => error.into(),
    }
}

fn report(recovered: &RecoveredLineage, checkpoint: LineageCheckpoint) -> LineageDrainReport {
    LineageDrainReport {
        checkpoint,
        completed_pages: recovered.completed_pages,
        page_count: recovered.pages.manifest.page_count,
        fact_count: recovered.pages.manifest.fact_count,
        complete: recovered.next.is_none()
            && recovered.completed_pages == recovered.pages.manifest.page_count,
    }
}

pub(crate) use super::projection_now_ms as now_ms;
