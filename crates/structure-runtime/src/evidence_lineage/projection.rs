use std::{
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};

use domain::structure::StructureResourcePolicy;
use persistence_sqlite::repositories::evidence_lineage_repo::{
    EvidenceLineageRepo, ProjectionClaim, ProjectionExecutionCache, ProjectionProgress,
    ProjectionState, SnapshotExecutionEvidence,
};
use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::{
    manifest::{self, LineageCheckpoint},
    page_storage,
    pages::{LineageManifest, StoredPage},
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
    pub(crate) fn begin_investigation(&mut self) -> bool {
        if self.investigation || !manifest::has_investigation(&self.pages.manifest) {
            return false;
        }
        self.next = self.pages.manifest.last_page.clone();
        self.completed_pages = 0;
        self.claim = None;
        self.snapshot = None;
        self.investigation = true;
        self.prefetch = None;
        true
    }

    pub(crate) fn finish_investigation_failure(
        &self,
        connection: &Connection,
    ) -> LineagePublicationResult<()> {
        let claim = self
            .claim
            .as_ref()
            .ok_or(LineagePublicationError::Binding)?;
        super::investigation::record_failure(connection, &claim.case_id, &claim.intent_id)
    }

    pub(crate) fn is_investigation(&self) -> bool {
        self.investigation
    }
}

pub fn drain(
    connection: &Connection,
    recovered: &mut RecoveredLineage,
    projection_owner: &str,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    page_budget: Option<u32>,
) -> LineagePublicationResult<LineageDrainReport> {
    drain_cached(
        connection,
        recovered,
        projection_owner,
        policy,
        cancel,
        page_budget,
        &mut None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn drain_cached<'connection>(
    connection: &'connection Connection,
    recovered: &mut RecoveredLineage,
    projection_owner: &str,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    page_budget: Option<u32>,
    validation_cache: &mut Option<ProjectionExecutionCache<'connection>>,
) -> LineagePublicationResult<LineageDrainReport> {
    if !connection.is_autocommit() || page_budget == Some(0) {
        return Err(LineagePublicationError::Binding);
    }
    recovered.pages.manifest.require_policy(policy)?;
    let projection = if recovered.investigation {
        manifest::INVESTIGATION
    } else {
        manifest::PROJECTION
    };
    let checkpoint = recovered.pages.identity.checkpoint(projection)?;
    if recovered.claim.is_none() && !claim(connection, recovered, &checkpoint, projection_owner)? {
        return Ok(report(recovered, checkpoint));
    }
    let mut published = 0u32;
    while let Some(cursor) = recovered.next.clone() {
        if page_budget.is_some_and(|limit| published >= limit) {
            break;
        }
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        let verified = match recovered.prefetch.take() {
            Some(pending) => pending.finish(&cursor)?,
            None => page_storage::read_page(
                recovered.pages.native.store()?,
                &recovered.pages.manifest,
                &cursor,
            )?,
        };
        let snapshot_page = recovered
            .snapshot
            .as_mut()
            .map(|snapshot| snapshot.page(&verified))
            .transpose()?;
        let page = verified.page();
        let evidence = snapshot_page.as_ref().map(|page| page.evidence());
        let next = page.previous.clone();
        let next_page = if let Some(next) = &next {
            super::page_prefetch::PagePrefetch::start(
                recovered.pages.native.store()?,
                &recovered.pages.manifest,
                next,
            )?
        } else {
            None
        };
        let completed = recovered
            .completed_pages
            .checked_add(1)
            .ok_or(LineagePublicationError::Binding)?;
        let progress = ProjectionProgress {
            completed_items: completed,
            cursor: next.as_ref().map(serde_json::to_string).transpose()?,
        };
        let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
        recovered.pages.native.store()?;
        *validation_cache = publish_page(
            connection,
            &tx,
            PageProjection {
                manifest: &recovered.pages.manifest,
                claim: recovered
                    .claim
                    .as_ref()
                    .ok_or(LineagePublicationError::Binding)?,
                investigation: recovered.investigation,
            },
            page,
            evidence,
            validation_cache.take(),
            &progress,
        )?;
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        recovered.pages.native.store()?;
        tx.commit().map_err(persistence_sqlite::DbError::from)?;
        if let Some(page) = snapshot_page {
            page.committed();
        }
        recovered.prefetch = next_page;
        recovered.next = next;
        recovered.completed_pages = completed;
        published += 1;
    }
    Ok(report(recovered, checkpoint))
}

fn publish_page<'connection>(
    connection: &'connection Connection,
    tx: &Transaction<'_>,
    projection: PageProjection<'_>,
    page: &StoredPage,
    evidence: Option<&SnapshotExecutionEvidence>,
    cache: Option<ProjectionExecutionCache<'connection>>,
    progress: &ProjectionProgress,
) -> LineagePublicationResult<Option<ProjectionExecutionCache<'connection>>> {
    let claim = projection.claim;
    if projection.investigation {
        for fact in page.facts.iter().rev() {
            super::topology_projection::project(tx, fact)?;
            super::analysis_links::project(tx, fact)?;
        }
        checkpoint_page(tx, claim, progress, projection.manifest.page_count)?;
        return Ok(None);
    }
    let mut authority =
        EvidenceLineageRepo::new(tx).projection_execution_authority(tx, claim, now_ms()?, cache)?;
    EvidenceLineageRepo::new(tx).publish_projection_page_in_transaction(
        tx,
        &page.facts,
        "system",
        evidence,
        &mut authority,
    )?;
    Ok(Some(authority.complete_page(
        connection,
        claim,
        progress,
        projection.manifest.page_count,
        now_ms()?,
        LEASE_MS,
    )?))
}

fn checkpoint_page(
    tx: &Transaction<'_>,
    claim: &ProjectionClaim,
    progress: &ProjectionProgress,
    page_count: u64,
) -> LineagePublicationResult<()> {
    let repository = EvidenceLineageRepo::new(tx);
    if progress.completed_items == page_count && progress.cursor.is_none() {
        repository.finish_projection_in_transaction(tx, claim, progress, now_ms()?, None)?;
    } else {
        if progress.completed_items >= page_count || progress.cursor.is_none() {
            return Err(LineagePublicationError::Binding);
        }
        repository.checkpoint_projection_in_transaction(
            tx,
            claim,
            progress,
            now_ms()?,
            LEASE_MS,
        )?;
    }
    Ok(())
}

fn claim(
    connection: &Connection,
    recovered: &mut RecoveredLineage,
    checkpoint: &LineageCheckpoint,
    owner: &str,
) -> LineagePublicationResult<bool> {
    let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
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
        tx.commit().map_err(persistence_sqlite::DbError::from)?;
        return Ok(false);
    }
    recovered.claim = Some(repository.claim_projection_in_transaction(
        &tx,
        &checkpoint.case_id,
        &checkpoint.intent_id,
        owner,
        now_ms()?,
        LEASE_MS,
    )?);
    tx.commit().map_err(persistence_sqlite::DbError::from)?;
    Ok(true)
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

pub(super) fn now_ms() -> LineagePublicationResult<u64> {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_millis(),
    )
    .map_err(|_| LineagePublicationError::Binding)
}
