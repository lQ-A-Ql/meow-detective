use std::sync::atomic::AtomicBool;

use domain::structure::StructureResourcePolicy;
use persistence_source::{runtime::open_source_read_only, ArchiveHistory, ArchiveWriter};
use persistence_sqlite::repositories::{
    EvidenceLineageRepo, LineageArchiveRecord as NativeRecord,
    LineageArchiveRegistration as Registration, PreparedProjectionBatch, ProjectionProgress,
    ProjectionSession, SnapshotExecutionEvidence, VerifiedLineagePage,
};
use persistence_sqlite::CaseWriteSession;
use source_kernel::resources::{current_pool, ResourceError, ResourcePermit, Resources};

use super::super::{
    LineageManifest, LineageOrigin, LineagePublicationError as Error,
    LineagePublicationResult as Result, RecoveredLineage,
};
use super::{claim, load_current_page, measure_wall, now_ms, ProjectionLease, LEASE_MS};

pub(super) fn investigate(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
) -> Result<()> {
    if recovered.completed_pages != 0 {
        return Err(Error::ArchiveProgressConflict);
    }
    let checkpoint = recovered
        .pages
        .identity
        .checkpoint(super::manifest::PROJECTION)?;
    if !EvidenceLineageRepo::new(connection)
        .has_processing_archive(&checkpoint.case_id, &checkpoint.intent_id)?
    {
        return Err(Error::ArchiveRegistrationMissing);
    }
    evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
    let mut claim = super::lease::claim_for_page(connection, recovered, lease)?;
    let manifest = &recovered.pages.manifest;
    let source = manifest.binding.receipt.generation().source_revision();
    let progress = ProjectionProgress {
        completed_items: manifest.page_count,
        cursor: None,
    };
    connection.with_durable_publication(|connection| {
        session.commit(connection, |session, tx| -> Result<_> {
            recovered.pages.native.store()?;
            let mut page = super::lease::with_authority(
                tx,
                manifest,
                lease,
                &mut claim,
                0,
                None,
                |claim, now| session.begin_investigation(tx, claim, now),
            )?;
            page.register_archive(&checkpoint.intent_id, source)
                .map_err(super::page_error)?;
            evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
            Ok(session.complete_investigation(
                page,
                &progress,
                manifest.page_count,
                now_ms()?,
                LEASE_MS,
            )?)
        })
    })?;
    recovered.claim = Some(claim);
    recovered.next = None;
    recovered.completed_pages = manifest.page_count;
    Ok(())
}

pub(in super::super) struct ArchiveBuild {
    writer: ArchiveWriter,
    previous: ArchivePrior,
    object_version: Option<domain::structure::StorageObjectVersion>,
    _permit: ResourcePermit,
}

enum ArchivePrior {
    Exact(Vec<Registration>),
    Indexed {
        history: Box<ArchiveHistory>,
        _permit: ResourcePermit,
    },
}

fn kind(manifest: &LineageManifest) -> Option<&'static str> {
    match &manifest.origin {
        LineageOrigin::Snapshot {
            native_kind: Some(name),
            ..
        } if name == "namespace" && manifest.binding.parser_id == "native-namespace" => {
            Some("namespace")
        }
        LineageOrigin::Snapshot {
            analysis_profile: Some(name),
            ..
        } if name == "native-processing" && manifest.binding.parser_id == "native-processing" => {
            Some("native-processing")
        }
        _ => None,
    }
}

pub(super) fn uses_archive(recovered: &RecoveredLineage) -> bool {
    let manifest = &recovered.pages.manifest;
    manifest.fact_count > 1 && kind(manifest).is_some()
}

impl ArchiveBuild {
    fn start(
        connection: &CaseWriteSession,
        recovered: &RecoveredLineage,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let manifest = &recovered.pages.manifest;
        let kind = kind(manifest).ok_or(Error::Binding)?;
        let source = manifest.binding.receipt.generation().source_revision();
        let permit = current_pool().try_acquire(
            Resources {
                bytes: 40 * 1024 * 1024,
                handles: 8,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let object_version = if kind == "native-processing" {
            source_kernel::source_runtime::object_version_for_revision(connection, source)?
        } else {
            None
        };
        let repo = EvidenceLineageRepo::new(connection);
        let prior_sequence =
            repo.archive_sequence(&source.case_id, &source.source_id, source.revision, kind)?;
        let previous: Vec<_> = repo
            .archives(&source.case_id, prior_sequence)?
            .into_iter()
            .filter(|r| {
                r.seal.kind == kind
                    && r.seal.source_id == source.source_id
                    && r.seal.revision == source.revision
            })
            .collect();
        let root = connection.case_root()?.ok_or(Error::Binding)?;
        // Do not scan an entire history for a small append. Bound the
        // up-front work as well as the filter's retained memory.
        let new_records = manifest.fact_count - 1;
        let prior_records = previous
            .iter()
            .fold(0u64, |count, r| count.saturating_add(r.seal.count));
        let previous = if new_records >= 1024
            && prior_records <= new_records.saturating_mul(16)
            && ArchiveHistory::fits(&previous)
        {
            match current_pool().try_acquire(
                Resources {
                    bytes: 16 * 1024 * 1024,
                    handles: 1,
                    ..Default::default()
                },
                Some(cancel),
            ) {
                Ok(permit) => ArchivePrior::Indexed {
                    history: Box::new(measure_wall("lineageArchiveHistoryIndex", || {
                        ArchiveHistory::prepare(&root, previous, cancel)
                    })?),
                    _permit: permit,
                },
                Err(ResourceError::Busy | ResourceError::Limit { .. }) => {
                    ArchivePrior::Exact(previous)
                }
                Err(error) => return Err(error.into()),
            }
        } else {
            ArchivePrior::Exact(previous)
        };
        let writer = ArchiveWriter::begin(
            &root,
            &recovered.pages.identity.publication_sha256,
            prior_sequence,
            &manifest.binding.receipt,
            kind,
            manifest.fact_count - 1,
        )?;
        Ok(Self {
            writer,
            previous,
            object_version,
            _permit: permit,
        })
    }

    fn append_page(
        &mut self,
        connection: &CaseWriteSession,
        manifest: &LineageManifest,
        verified: &VerifiedLineagePage,
        evidence: &SnapshotExecutionEvidence,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> Result<()> {
        let repo = EvidenceLineageRepo::new(connection);
        let page = verified.page();
        for (pos, fact) in page.facts.iter().enumerate().rev() {
            evidence_core::reader::check_read_control(cancel, deadline)?;
            // The single summary fact is the target/analysis receipt used by ordinary reports.
            if page.index == 0 && pos == 0 {
                continue;
            }
            let link = super::super::publication::execution_link(&manifest.binding, fact)?;
            repo.validate_archive_record(fact, &link, evidence, self.object_version.as_ref())?;
            self.writer.append(
                NativeRecord {
                    version: fact.version.clone(),
                    relation: fact.relation,
                    execution: link,
                    page: verified.cursor().page_sha256.clone(),
                    position: pos.try_into().map_err(|_| Error::Binding)?,
                    previous: None,
                    first_publication: false,
                },
                |index, key| match &mut self.previous {
                    ArchivePrior::Exact(registrations) => Ok(repo
                        .archive_lookup(registrations, index, key)?
                        .map(|(_, record)| record)),
                    ArchivePrior::Indexed { history, .. } => history.lookup(index, key),
                },
            )?;
        }
        self.writer.complete_page()?;
        Ok(())
    }
}

pub(super) fn advance(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    limit: Option<u32>,
) -> Result<()> {
    if recovered.archive.is_none() && recovered.completed_pages != 0 {
        recover_interrupted_archive(connection, recovered, lease, policy, cancel)?;
    }
    if recovered.claim.is_none() && !claim(connection, recovered, lease.checkpoint, lease.owner)? {
        return Err(Error::Binding);
    }
    if recovered.archive.is_none() {
        recovered.archive = Some(ArchiveBuild::start(connection, recovered, cancel)?);
    }
    for _ in 0..limit.unwrap_or(u32::MAX) {
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        let cursor = recovered.next.clone().ok_or(Error::Binding)?;
        let (page, _, _permit) = load_current_page(recovered, &cursor, cancel)?;
        let manifest = &recovered.pages.manifest;
        let membership = recovered
            .snapshot
            .as_mut()
            .ok_or(Error::Binding)?
            .page(&page)?;
        let build = recovered.archive.as_mut().ok_or(Error::Binding)?;
        measure_wall("lineageArchivePage", || {
            build.append_page(
                connection,
                manifest,
                &page,
                membership.evidence(),
                cancel,
                policy.deadline_unix_ms,
            )
        })?;
        if page.page().previous.is_none() {
            finalize_archive(
                connection,
                &mut recovered.archive,
                &mut recovered.claim,
                &recovered.pages,
                lease,
                policy,
                cancel,
                session,
                &page,
                membership.evidence(),
            )?;
        }
        membership.committed();
        recovered.next = page.page().previous.clone();
        recovered.completed_pages += 1;
        if recovered.next.is_none() {
            break;
        }
    }
    Ok(())
}

fn recover_interrupted_archive(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> Result<()> {
    // A failed final registration can consume the in-memory builder without
    // committing any of its pages. Recover that same archive from the durable
    // cursor; a partial SQLite publication cannot switch storage routes.
    if recovered.claim.is_none() {
        return Err(Error::ArchiveProgressConflict);
    }
    let root = connection.case_root()?.ok_or(Error::Binding)?;
    let mut restarted = super::super::recover(connection, &root, lease.checkpoint, policy, cancel)?;
    if restarted.completed_pages != 0 {
        return Err(Error::ArchiveProgressConflict);
    }
    restarted.claim = recovered.claim.take();
    *recovered = restarted;
    Ok(())
}

fn prepare_archive_finalization(
    connection: &CaseWriteSession,
    manifest: &LineageManifest,
    seal: persistence_sqlite::repositories::ArchiveSeal,
    cancel: &AtomicBool,
) -> Result<(
    Option<persistence_source::runtime::ReadOnlySourceStorageHandle>,
    Option<ResourcePermit>,
    persistence_sqlite::repositories::PreparedArchiveRegistration,
)> {
    let generation = manifest.binding.receipt.generation();
    let source = generation.source_revision();
    let catalog = if seal.kind == "native-processing" {
        let root = connection.case_root()?.ok_or(Error::Binding)?;
        let active = open_source_read_only(&root, &source.source_id)?;
        let catalog = active.catalog_handle(&source.source_id)?;
        if source_kernel::source_runtime::catalog_generation(source, &catalog)? != *generation {
            return Err(Error::Binding);
        }
        Some(catalog)
    } else {
        None
    };
    const PREDECODE_BYTES: usize = 32 * 1024 * 1024;
    let predecode_permit = if seal.kind == "native-processing" {
        match current_pool().try_acquire(
            Resources {
                bytes: PREDECODE_BYTES as u64,
                ..Default::default()
            },
            Some(cancel),
        ) {
            Ok(permit) => Some(permit),
            Err(ResourceError::Busy | ResourceError::Limit { .. }) => None,
            Err(error) => return Err(error.into()),
        }
    } else {
        None
    };
    let predecode_bytes = if predecode_permit.is_some() {
        PREDECODE_BYTES
    } else {
        0
    };
    let prepared = measure_wall("lineageArchiveVerify", || {
        EvidenceLineageRepo::new(connection).prepare_archive_registration(
            &source.case_id,
            seal,
            cancel,
            predecode_bytes,
        )
    })?;
    Ok((catalog, predecode_permit, prepared))
}

#[allow(clippy::too_many_arguments)]
fn finalize_archive(
    connection: &mut CaseWriteSession,
    archive: &mut Option<ArchiveBuild>,
    claim_slot: &mut Option<persistence_sqlite::repositories::ProjectionClaim>,
    pages: &super::super::page_writer::SealedPages<
        persistence_source::analysis_results::ReadOnlySourcePageStorage,
    >,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    page: &VerifiedLineagePage,
    evidence: &SnapshotExecutionEvidence,
) -> Result<()> {
    let manifest = &pages.manifest;
    let build = archive.take().ok_or(Error::Binding)?;
    let seal = build.writer.seal(
        &manifest.binding.receipt,
        kind(manifest).ok_or(Error::Binding)?,
    )?;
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
    let source = manifest.binding.receipt.generation().source_revision();
    loop {
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        let (catalog, _predecode_permit, prepared) =
            prepare_archive_finalization(connection, manifest, seal.clone(), cancel)?;
        let catalog_snapshot = catalog.as_ref().map(|catalog| catalog.snapshot());
        let outcome = connection.with_durable_publication(|connection| {
            session.commit(connection, |session, tx| -> Result<_> {
                evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
                EvidenceLineageRepo::new(tx).require_prepared_archive_history(
                    tx,
                    &claim.case_id,
                    &prepared,
                )?;
                pages.native.store()?;
                // Archive pages are private until the final registration commits.
                let mut authority = super::lease::with_authority(
                    tx,
                    manifest,
                    lease,
                    &mut claim,
                    0,
                    None,
                    |claim, now| session.authority(tx, claim, now),
                )?;
                let repo = EvidenceLineageRepo::new(tx);
                repo.publish_prepared_projection_in_page(
                    tx,
                    &summary,
                    "system",
                    Some(evidence),
                    &mut authority,
                )?;
                repo.register_archive(tx, &mut authority, &prepared, cancel, |file_id| {
                    let (catalog, snapshot) = catalog
                        .as_ref()
                        .zip(catalog_snapshot.as_ref())
                        .ok_or(persistence_sqlite::repositories::LineageRepoError::Binding(
                            "archive parent catalog",
                        ))?;
                    catalog
                        .catalog_contains(snapshot, &source.source_id, file_id)
                        .map_err(|error| {
                            persistence_sqlite::DbError::Io(std::io::Error::other(error)).into()
                        })
                })?;
                evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
                super::canonical_batch::complete_canonical_page(
                    tx,
                    authority,
                    &claim,
                    &progress,
                    manifest.page_count,
                )
            })
        });
        if archive_history_changed(&outcome) {
            continue;
        }
        outcome?;
        *claim_slot = Some(claim);
        return Ok(());
    }
}

fn archive_history_changed(outcome: &Result<()>) -> bool {
    let changed = matches!(
        outcome,
        Err(Error::Repository(
            persistence_sqlite::repositories::LineageRepoError::ArchiveHistoryChanged,
        ))
    );
    if changed {
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveHistoryRetry",
            "archive registrations changed before publication; rebuilding outside the write lock");
    }
    changed
}
