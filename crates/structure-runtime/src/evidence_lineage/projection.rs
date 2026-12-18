use std::{
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ProjectionClaim;
use persistence_sqlite::repositories::ProjectionPageCommit;
use persistence_sqlite::repositories::ProjectionProgress;
use persistence_sqlite::repositories::ProjectionSession;
use persistence_sqlite::repositories::ProjectionState;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;
use persistence_sqlite::repositories::VerifiedLineagePage;
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use super::{
    manifest::{self, LineageCheckpoint},
    page_storage,
    pages::LineageManifest,
    projection_pipeline::{self, PreparedPagePipeline},
    recovery::RecoveredLineage,
    LineagePublicationError, LineagePublicationResult, PreparedLineage,
};

pub(super) const LEASE_MS: u32 = 300_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineageDrainReport {
    pub checkpoint: LineageCheckpoint,
    pub completed_pages: u64,
    pub page_count: u64,
    pub fact_count: u64,
    pub complete: bool,
}

struct ProjectionLease<'a> {
    checkpoint: &'a LineageCheckpoint,
    owner: &'a str,
}

struct PageProjection<'a> {
    manifest: &'a LineageManifest,
    claim: &'a ProjectionClaim,
    investigation: bool,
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
    while let Some(cursor) = recovered.next.clone() {
        if page_budget.is_some_and(|limit| published >= limit) {
            break;
        }
        drain_page(
            connection, recovered, &cursor, &lease, policy, cancel, session,
        )?;
        published += 1;
    }
    Ok(report(recovered, checkpoint))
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

fn drain_page(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    cursor: &super::pages::LineagePageCursor,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
) -> LineagePublicationResult<()> {
    evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
    let (verified, prefetched_batch, prefetched_permit) =
        load_current_page(recovered, cursor, cancel)?;
    let next = verified.page().previous.clone();
    let completed = recovered
        .completed_pages
        .checked_add(1)
        .ok_or(LineagePublicationError::Binding)?;
    let progress = ProjectionProgress {
        completed_items: completed,
        cursor: next.as_ref().map(serde_json::to_string).transpose()?,
    };
    let pipeline = if recovered.investigation {
        drop(prefetched_batch);
        drop(prefetched_permit);
        None
    } else {
        Some(projection_pipeline::prepare_page_pipeline(
            &verified,
            &recovered.pages.manifest,
            prefetched_batch,
            prefetched_permit,
            next.is_some(),
            cancel,
            policy.deadline_unix_ms,
        )?)
    };
    let next_page = next
        .as_ref()
        .map(|cursor| {
            super::page_prefetch::PagePrefetch::start(
                recovered.pages.native.store()?,
                &recovered.pages.manifest,
                cursor,
                !recovered.investigation,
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
    let snapshot_page = recovered
        .snapshot
        .as_mut()
        .map(|snapshot| snapshot.page(&verified))
        .transpose()?;
    let evidence = snapshot_page.as_ref().map(|page| page.evidence());
    session.commit(connection, |session, tx| -> LineagePublicationResult<_> {
        recovered.pages.native.store()?;
        let committed = publish_page(
            tx,
            PageProjection {
                manifest: &recovered.pages.manifest,
                claim: recovered
                    .claim
                    .as_ref()
                    .ok_or(LineagePublicationError::Binding)?,
                investigation: recovered.investigation,
            },
            &verified,
            pipeline,
            evidence,
            session,
            &progress,
            cancel,
            policy.deadline_unix_ms,
        )?;
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        recovered.pages.native.store()?;
        Ok(committed)
    })?;
    if let Some(page) = snapshot_page {
        page.committed();
    }
    recovered.prefetch = next_page;
    recovered.next = next;
    recovered.completed_pages = completed;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn publish_page<'connection>(
    tx: &CaseWriteTx<'connection>,
    projection: PageProjection<'_>,
    verified: &VerifiedLineagePage,
    pipeline: Option<PreparedPagePipeline>,
    evidence: Option<&SnapshotExecutionEvidence>,
    session: &mut ProjectionSession,
    progress: &ProjectionProgress,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> LineagePublicationResult<ProjectionPageCommit> {
    let claim = projection.claim;
    if projection.investigation {
        let mut writer = session.begin_investigation(tx, claim, now_ms()?)?;
        for fact in verified.page().facts.iter().rev() {
            super::topology_projection::project(tx, fact)?;
            writer
                .project_analysis(&fact.version.definition().subject)
                .map_err(page_error)?;
        }
        return Ok(session.complete_investigation(
            writer,
            progress,
            projection.manifest.page_count,
            now_ms()?,
            LEASE_MS,
        )?);
    }
    let pipeline = pipeline.ok_or(LineagePublicationError::Binding)?;
    let mut authority = session.authority(tx, claim, now_ms()?)?;
    pipeline.publish(
        tx,
        &mut authority,
        verified,
        evidence,
        cancel,
        deadline_unix_ms,
    )?;
    Ok(ProjectionPageCommit::Canonical(Box::new(
        authority.complete_page(
            tx,
            claim,
            progress,
            projection.manifest.page_count,
            now_ms()?,
            LEASE_MS,
        )?,
    )))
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
