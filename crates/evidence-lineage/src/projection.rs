use std::{sync::atomic::AtomicBool, time::Duration};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::ProjectionSession;
use persistence_sqlite::CaseWriteSession;

use super::{
    manifest::{self, LineageCheckpoint},
    page_storage,
    recovery::RecoveredLineage,
    LineagePublicationError, LineagePublicationResult, PreparedLineage,
};

mod canonical_batch;
mod investigation;
mod lease;
use investigation::drain_investigation_page;
use lease::claim;
mod archive;
mod archive_finalize;
pub(super) use archive::{ArchiveBuild, ArchiveFinalization, ArchivePage};
pub(super) use canonical_batch::drain_canonical_batch;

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
    pub waiting_for_writer: bool,
    pub retried: bool,
}

pub(super) struct ProjectionLease<'a> {
    pub(super) checkpoint: &'a LineageCheckpoint,
    pub(super) owner: &'a str,
    pub(super) duration_ms: u32,
}

impl PreparedLineage {
    pub fn into_projection(self) -> LineagePublicationResult<RecoveredLineage> {
        let next = self.pages.manifest.last_page.clone();

        let snapshot = self
            .snapshot
            .map(|evidence| {
                evidence.seal_lineage_projection(self.pages.binding_blake3.clone(), next.clone())
            })
            .transpose()?;
        Ok(RecoveredLineage {
            archive: None,
            archive_finalization: None,
            archive_page: None,
            archive_retries: 0,
            pages: self.pages,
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
    pub fn binding(&self) -> &super::LineageBinding {
        &self.pages.manifest.binding
    }

    pub fn into_investigation(mut self) -> Option<Self> {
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
        self.archive_retries = 0;
        self.prefetch = None;
        Some(self)
    }

    pub fn is_investigation(&self) -> bool {
        self.investigation
    }

    pub fn uses_private_archive(&self) -> bool {
        !self.investigation && archive::uses_archive(self)
    }

    fn archive_registration_ready(&self) -> bool {
        self.archive_finalization
            .as_ref()
            .is_some_and(ArchiveFinalization::is_prepared)
    }

    pub fn drain_scheduler_turn(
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
pub fn drain_in_session(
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
    let lease = ProjectionLease {
        checkpoint: &checkpoint,
        owner: projection_owner,
        duration_ms: session.lease_duration_ms.get(),
    };
    if recovered.next.is_none() && recovered.claim.is_none() {
        claim(connection, recovered, &lease)?;
    }
    if recovered.next.is_some() && archive::uses_archive(recovered) {
        let (waiting_for_writer, retried) = drain_archive_window(
            connection,
            recovered,
            &lease,
            policy,
            cancel,
            session,
            investigation,
            one_turn,
            page_budget,
            namespace_writer_outstanding,
        )?;
        return Ok(report(recovered, checkpoint, waiting_for_writer, retried));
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
    Ok(report(recovered, checkpoint, false, false))
}

#[allow(clippy::too_many_arguments)]
fn drain_archive_window(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    investigation: bool,
    one_turn: bool,
    page_budget: Option<u32>,
    namespace_writer_outstanding: bool,
) -> LineagePublicationResult<(bool, bool)> {
    if investigation {
        archive::investigate(connection, recovered, lease, policy, cancel, session)?;
        return Ok((false, false));
    }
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
            return Ok((true, false));
        }
        Some(limit)
    } else {
        page_budget
    };
    let retried = archive::advance(
        connection, recovered, lease, policy, cancel, session, limit, one_turn,
    )?;
    Ok((false, retried))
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
            &recovered.pages.binding_blake3,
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
    persistence_sqlite::repositories::VerifiedLineagePage,
    Option<persistence_sqlite::repositories::PreparedProjectionBatch>,
    Option<source_kernel::resources::ResourcePermit>,
);

pub(super) fn load_current_page(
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
                &recovered.pages.binding_blake3,
                cursor,
                cancel,
            )?,
            None,
            None,
        )),
    }
}

pub(super) fn elapsed_ns(duration: std::time::Duration) -> u64 {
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

pub(super) fn page_error(
    error: persistence_sqlite::repositories::LineageRepoError,
) -> LineagePublicationError {
    use persistence_sqlite::repositories::LineageRepoError;
    match error {
        LineageRepoError::Database(error) => LineagePublicationError::Database(error),
        error => error.into(),
    }
}

fn report(
    recovered: &RecoveredLineage,
    checkpoint: LineageCheckpoint,
    waiting_for_writer: bool,
    retried: bool,
) -> LineageDrainReport {
    LineageDrainReport {
        checkpoint,
        completed_pages: recovered.completed_pages,
        page_count: recovered.pages.manifest.page_count,
        fact_count: recovered.pages.manifest.fact_count,
        waiting_for_writer,
        retried,
        complete: recovered.next.is_none()
            && recovered.completed_pages == recovered.pages.manifest.page_count,
    }
}

pub(crate) use super::projection_now_ms as now_ms;
