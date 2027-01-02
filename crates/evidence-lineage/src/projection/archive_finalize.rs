use std::sync::atomic::AtomicBool;

use domain::structure::StructureResourcePolicy;
use persistence_source::runtime::open_source_read_only;
use persistence_sqlite::repositories::{
    EvidenceLineageRepo, LineageRepoError, PreparedArchiveRegistration, PreparedProjectionBatch,
    ProjectionClaim, ProjectionProgress, ProjectionSession, SnapshotExecutionEvidence,
    VerifiedLineagePage,
};
use persistence_sqlite::CaseWriteSession;

use super::super::{
    LineageManifest, LineagePublicationError as Error, LineagePublicationResult as Result,
};
use super::archive::{kind, ArchiveFinalization};
use super::ProjectionLease;

fn open_archive_catalog(
    connection: &CaseWriteSession,
    manifest: &LineageManifest,
) -> Result<Option<persistence_source::runtime::ReadOnlySourceStorageHandle>> {
    let generation = manifest.binding.receipt.generation();
    let source = generation.source_revision();
    if kind(manifest) == Some("native-processing") {
        let root = connection.case_root()?.ok_or(Error::Binding)?;
        let active = open_source_read_only(&root, &source.source_id)?;
        let catalog = active.catalog_handle(&source.source_id)?;
        if source_kernel::source_runtime::catalog_generation(source, &catalog)? != *generation {
            return Err(Error::Binding);
        }
        Ok(Some(catalog))
    } else {
        Ok(None)
    }
}

pub(super) enum Registration {
    Committed,
    Refresh,
    Rebuild,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finalize_archive(
    connection: &mut CaseWriteSession,
    finalization: &mut ArchiveFinalization,
    claim_slot: &mut Option<ProjectionClaim>,
    pages: &super::super::page_writer::SealedPages,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    page: &VerifiedLineagePage,
    evidence: &SnapshotExecutionEvidence,
) -> Result<Registration> {
    let manifest = &pages.manifest;
    let count = page.page().facts.len();
    let summary = PreparedProjectionBatch::prepare_serial(
        page,
        &manifest.binding.execution_binding(),
        count - 1..count,
        8 * 1024 * 1024,
    )?;
    let mut claim = claim_slot.clone().ok_or(Error::Binding)?;
    let progress = ProjectionProgress {
        completed_items: manifest.page_count,
        cursor: None,
    };
    evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
    let prepared = finalization.prepared.as_ref().ok_or(Error::Binding)?;
    let catalog = open_archive_catalog(connection, manifest)?;
    let mut prior_changed = false;
    let outcome = commit_archive_registration(
        connection,
        session,
        pages,
        lease,
        policy,
        cancel,
        &mut claim,
        &progress,
        &summary,
        evidence,
        prepared,
        finalization.seal.prior_sequence,
        catalog.as_ref(),
        &mut prior_changed,
    );
    if prior_changed
        && matches!(
            outcome,
            Err(Error::Repository(LineageRepoError::HeadConflict))
        )
    {
        return Ok(Registration::Rebuild);
    }
    if archive_history_changed(&outcome) {
        return Ok(Registration::Refresh);
    }
    outcome?;
    *claim_slot = Some(claim);
    Ok(Registration::Committed)
}

#[allow(clippy::too_many_arguments)]
fn commit_archive_registration(
    connection: &mut CaseWriteSession,
    session: &mut ProjectionSession,
    pages: &super::super::page_writer::SealedPages,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    claim: &mut ProjectionClaim,
    progress: &ProjectionProgress,
    summary: &PreparedProjectionBatch,
    evidence: &SnapshotExecutionEvidence,
    prepared: &PreparedArchiveRegistration,
    prior_sequence: u64,
    catalog: Option<&persistence_source::runtime::ReadOnlySourceStorageHandle>,
    prior_changed: &mut bool,
) -> Result<()> {
    let manifest = &pages.manifest;
    let archive_kind = kind(manifest).ok_or(Error::Binding)?;
    let source = manifest.binding.receipt.generation().source_revision();
    let catalog_snapshot = catalog.map(|handle| handle.snapshot());
    connection.with_durable_publication(|connection| {
        let mut guard = None;
        let result = session.commit(connection, |session, tx| -> Result<_> {
            evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
            let repo = EvidenceLineageRepo::new(tx);
            if repo.archive_sequence(
                &claim.case_id,
                &source.source_id,
                source.revision,
                archive_kind,
            )? != prior_sequence
            {
                *prior_changed = true;
                return Err(LineageRepoError::HeadConflict.into());
            }
            repo.require_prepared_archive_history(tx, &claim.case_id, prepared)?;
            pages.native.store()?;
            // Archive pages are private until the final registration commits.
            let mut authority =
                super::lease::with_authority(tx, manifest, lease, claim, 0, None, |claim, now| {
                    session.authority(tx, claim, now)
                })?;
            repo.publish_prepared_projection_in_page(
                tx,
                summary,
                "system",
                Some(evidence),
                &mut authority,
            )?;
            repo.register_archive(tx, &mut authority, prepared, cancel, |file_id| {
                let (catalog, snapshot) = catalog
                    .zip(catalog_snapshot.as_ref())
                    .ok_or(LineageRepoError::Binding("archive parent catalog"))?;
                catalog
                    .catalog_contains(snapshot, &source.source_id, file_id)
                    .map_err(|error| {
                        persistence_sqlite::DbError::Io(std::io::Error::other(error)).into()
                    })
            })?;
            evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
            let page = super::canonical_batch::complete_canonical_page(
                tx,
                authority,
                claim,
                progress,
                manifest.page_count,
                lease.duration_ms,
            )?;
            // All Meta reads and SQLite writes precede the guard. Hold it until COMMIT returns.
            guard = Some(prepared.hold_for_commit()?);
            Ok(page)
        });
        drop(guard);
        result
    })
}

fn archive_history_changed(outcome: &Result<()>) -> bool {
    let changed = matches!(
        outcome,
        Err(Error::Repository(LineageRepoError::ArchiveHistoryChanged))
    );
    if changed {
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveHistoryRetry",
            "archive registrations changed before publication; rebuilding outside the write lock");
    }
    changed
}
