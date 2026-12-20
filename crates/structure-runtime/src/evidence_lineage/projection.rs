use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ProjectionClaim;
use persistence_sqlite::repositories::ProjectionPageCommit;
use persistence_sqlite::repositories::ProjectionProgress;
use persistence_sqlite::repositories::ProjectionSession;
use persistence_sqlite::repositories::ProjectionState;
use persistence_sqlite::repositories::VerifiedLineagePage;
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};
use source_kernel::resources::{current_pool, ResourceError, Resources};

use super::{
    manifest::{self, LineageCheckpoint},
    page_storage,
    pages::LineageManifest,
    projection_pipeline,
    recovery::RecoveredLineage,
    LineagePublicationError, LineagePublicationResult, PreparedLineage,
};

pub(super) const LEASE_MS: u32 = 300_000;
const MAX_COMMIT_PAGES: u32 = 16;
const MAX_COMMIT_FACTS: usize = 5_000;
const WRITE_WINDOW: Duration = Duration::from_millis(100);

#[derive(Clone, Copy)]
pub(super) enum DrainWindow {
    Pages(Option<u32>),
    SchedulerTurn(Duration),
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

struct PageProjection<'a> {
    manifest: &'a LineageManifest,
    claim: &'a ProjectionClaim,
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

    pub(crate) fn drain_scheduler_turn(
        &mut self,
        connection: &mut CaseWriteSession,
        projection_owner: &str,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
        session: &mut ProjectionSession,
    ) -> LineagePublicationResult<LineageDrainReport> {
        drain_with_window(
            connection,
            self,
            projection_owner,
            policy,
            cancel,
            DrainWindow::SchedulerTurn(WRITE_WINDOW),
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
    let (page_budget, one_turn, write_window) = match window {
        DrainWindow::Pages(budget) => (budget, false, WRITE_WINDOW),
        DrainWindow::SchedulerTurn(duration) => (None, true, duration),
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
            let per_page = (held / count).max(Duration::from_micros(1));
            target_pages = ((write_window.mul_f32(0.8).as_micros() / per_page.as_micros())
                .clamp(1, u128::from(MAX_COMMIT_PAGES))) as u32;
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

#[allow(clippy::too_many_arguments)]
pub(super) fn drain_canonical_batch(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    mut cursor: super::pages::LineagePageCursor,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    limit: u32,
    write_window: Duration,
) -> LineagePublicationResult<(u32, Duration)> {
    let start = Instant::now();
    let deadline = policy.deadline_unix_ms;
    let mut total_facts = 0usize;
    let mut pages = Vec::with_capacity(limit as usize);
    for offset in 0..limit {
        evidence_core::reader::check_read_control(cancel, deadline)?;
        let attempt = (|| -> LineagePublicationResult<_> {
            let (page, first, mut permit) = if offset == 0 {
                load_current_page(recovered, &cursor, cancel)?
            } else {
                let memory = current_pool().acquire(
                    Resources {
                        bytes: recovered.pages.manifest.page_bytes.saturating_mul(2),
                        ..Resources::default()
                    },
                    None,
                )?;
                let page = page_storage::read_page(
                    recovered.pages.native.store()?,
                    &recovered.pages.manifest,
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
            let membership = recovered
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.prepare_page(&page))
                .transpose()?;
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
    if recovered.claim.is_none() && !claim(connection, recovered, lease.checkpoint, lease.owner)? {
        return Err(LineagePublicationError::Binding);
    }
    let claim = recovered
        .claim
        .as_ref()
        .ok_or(LineagePublicationError::Binding)?;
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
            let mut authority = session.authority(tx, claim, now_ms()?)?;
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
            let checkpoint = measure_wall(
                "lineageCheckpointInTx",
                || -> LineagePublicationResult<_> {
                    Ok(ProjectionPageCommit::Canonical(Box::new(
                        authority.complete_page(
                            tx,
                            claim,
                            progress,
                            recovered.pages.manifest.page_count,
                            now_ms()?,
                            LEASE_MS,
                        )?,
                    )))
                },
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
    recovered.next = next;
    recovered.completed_pages = progress.completed_items;
    tracing::trace!(target: "meow_import_postprocess", stage = "lineageCommitBatch",
        pages = written, facts = written_facts, batches = 1_u32, elapsed_ns = elapsed_ns(held),
        "lineage projection batch committed");
    Ok((written, held))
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
    if recovered.claim.is_none() && !claim(connection, recovered, lease.checkpoint, lease.owner)? {
        return Err(LineagePublicationError::Binding);
    }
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
            let committed = publish_investigation_page(
                tx,
                PageProjection {
                    manifest: &recovered.pages.manifest,
                    claim: recovered
                        .claim
                        .as_ref()
                        .ok_or(LineagePublicationError::Binding)?,
                },
                &verified,
                session,
                &progress,
            )?;
            evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
            recovered.pages.native.store()?;
            Ok(committed)
        })
    })?;
    recovered.prefetch = next_page;
    recovered.next = next;
    recovered.completed_pages = completed;
    Ok(())
}

fn publish_investigation_page<'connection>(
    tx: &CaseWriteTx<'connection>,
    projection: PageProjection<'_>,
    verified: &VerifiedLineagePage,
    session: &mut ProjectionSession,
    progress: &ProjectionProgress,
) -> LineagePublicationResult<ProjectionPageCommit> {
    let mut writer = session.begin_investigation(tx, projection.claim, now_ms()?)?;
    for fact in verified.page().facts.iter().rev() {
        super::topology_projection::project(tx, fact)?;
        writer
            .project_analysis(&fact.version.definition().subject)
            .map_err(page_error)?;
    }
    measure_wall("lineageCheckpointInTx", || {
        Ok(session.complete_investigation(
            writer,
            progress,
            projection.manifest.page_count,
            now_ms()?,
            LEASE_MS,
        )?)
    })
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

fn claim(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    checkpoint: &LineageCheckpoint,
    owner: &str,
) -> LineagePublicationResult<bool> {
    let claim = connection.with_immediate_tx(|tx| {
        let repository = EvidenceLineageRepo::new(&tx);
        let intent = repository
            .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)?
            .ok_or(LineagePublicationError::Binding)?;
        let cursor = recovered
            .next
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        if intent.progress.completed_items != recovered.completed_pages
            || (recovered.completed_pages != 0 && intent.progress.cursor != cursor)
        {
            return Err(LineagePublicationError::Binding);
        }
        if intent.state == ProjectionState::Completed {
            if recovered.next.is_some()
                || recovered.completed_pages != recovered.pages.manifest.page_count
            {
                return Err(LineagePublicationError::Binding);
            }
            return Ok(None);
        }
        if intent.state == ProjectionState::Running
            && !repository.recover_expired_projection_for_run_in_transaction(
                tx,
                &recovered.pages.manifest.binding.owner.key,
                &checkpoint.intent_id,
                &intent.projection,
                now_ms()?,
            )?
        {
            return Err(
                persistence_sqlite::repositories::LineageRepoError::LostProjectionOwner.into(),
            );
        }
        let claim = repository.claim_projection_in_transaction(
            tx,
            &checkpoint.case_id,
            &checkpoint.intent_id,
            owner,
            now_ms()?,
            LEASE_MS,
        )?;
        Ok(Some(claim))
    })?;
    recovered.claim = claim;
    Ok(recovered.claim.is_some())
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

pub(crate) fn now_ms() -> LineagePublicationResult<u64> {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_millis(),
    )
    .map_err(|_| LineagePublicationError::Binding)
}
