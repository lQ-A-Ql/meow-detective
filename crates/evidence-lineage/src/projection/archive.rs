use std::sync::atomic::AtomicBool;

use domain::structure::StructureResourcePolicy;
use persistence_source::{ArchiveWriter, ARCHIVE_HISTORY_FILTER_BYTES};
use persistence_sqlite::repositories::{
    EvidenceLineageRepo, LineageArchiveRecord as NativeRecord, ProjectionProgress,
    ProjectionSession, SnapshotExecutionEvidence, VerifiedLineagePage,
};
use persistence_sqlite::CaseWriteSession;
use source_kernel::resources::{current_pool, ResourcePermit, Resources};

use super::super::{
    LineageManifest, LineageOrigin, LineagePublicationError as Error,
    LineagePublicationResult as Result, RecoveredLineage,
};
use super::{claim, load_current_page, measure_wall, now_ms, ProjectionLease};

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
                lease.duration_ms,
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
    previous: Option<Box<persistence_sqlite::repositories::HistoricalAssertionLookup>>,
    object_version: Option<domain::structure::StorageObjectVersion>,
    _permit: ResourcePermit,
}

pub(in super::super) struct ArchiveFinalization {
    pub(super) seal: persistence_sqlite::repositories::ArchiveSeal,
    pub(super) prepared: Option<persistence_sqlite::repositories::PreparedArchiveRegistration>,
    _permit: ResourcePermit,
}

impl ArchiveFinalization {
    pub(super) fn is_prepared(&self) -> bool {
        self.prepared.is_some()
    }

    pub(super) fn prepare(
        &mut self,
        connection: &CaseWriteSession,
        session: &mut ProjectionSession,
        cancel: &AtomicBool,
    ) -> Result<&persistence_sqlite::repositories::PreparedArchiveRegistration> {
        if self.prepared.is_none() {
            self.prepared = Some(measure_wall("lineageArchiveVerify", || {
                session.prepare_archive_registration(connection, self.seal.clone(), cancel)
            })?);
        }
        Ok(self.prepared.as_ref().expect("archive preflight complete"))
    }
}

pub(super) fn kind(manifest: &LineageManifest) -> Option<&'static str> {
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
        session: &mut ProjectionSession,
        recovered: &RecoveredLineage,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let manifest = &recovered.pages.manifest;
        let kind = kind(manifest).ok_or(Error::Binding)?;
        let source = manifest.binding.receipt.generation().source_revision();
        let repo = EvidenceLineageRepo::new(connection);
        let prior_sequence =
            repo.archive_sequence(&source.case_id, &source.source_id, source.revision, kind)?;
        let has_history = prior_sequence != 0;
        let permit = current_pool().try_acquire(
            Resources {
                bytes: 40 * 1024 * 1024 + ARCHIVE_HISTORY_FILTER_BYTES * u64::from(has_history),
                handles: 8 + u64::from(has_history) + u64::from(kind == "native-processing"),
                ..Default::default()
            },
            Some(cancel),
        )?;
        let object_version = if kind == "native-processing" {
            source_kernel::source_runtime::object_version_for_revision(connection, source)?
        } else {
            None
        };
        let root = connection.case_root()?.ok_or(Error::Binding)?;
        let previous = if has_history {
            let previous = repo
                .archives_for_source(
                    &source.case_id,
                    &source.source_id,
                    source.revision,
                    prior_sequence,
                )?
                .into_iter()
                .filter(|r| r.seal.kind == kind)
                .collect();
            Some(measure_wall("lineageArchiveHistoryIndex", || {
                session.prepare_assertion_history(connection, previous, cancel)
            })?)
        } else {
            None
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
            self.writer.append_with_assertion_history(
                NativeRecord {
                    version: fact.version.clone(),
                    relation: fact.relation,
                    execution: link,
                    page: verified.cursor().page_blake3.clone(),
                    position: pos.try_into().map_err(|_| Error::Binding)?,
                    previous: None,
                    first_publication: false,
                },
                |index, key| match &mut self.previous {
                    Some(history) => history(index, key),
                    None => Ok(None),
                },
            )?;
        }
        self.writer.complete_page()?;
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn advance(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
    limit: Option<u32>,
    defer_registration: bool,
) -> Result<()> {
    if recovered.archive.is_none()
        && recovered.archive_finalization.is_none()
        && recovered.completed_pages != 0
    {
        recover_interrupted_archive(connection, recovered, lease, policy, cancel)?;
    }
    if recovered.claim.is_none() && !claim(connection, recovered, lease)? {
        return Err(Error::Binding);
    }
    if recovered.archive.is_none() && recovered.archive_finalization.is_none() {
        recovered.archive = Some(ArchiveBuild::start(connection, session, recovered, cancel)?);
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
        let last = page.page().previous.is_none();
        if let Some(build) = recovered.archive.as_mut() {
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
            if last {
                let build = recovered.archive.take().ok_or(Error::Binding)?;
                let seal = build.writer.seal(
                    &manifest.binding.receipt,
                    kind(manifest).ok_or(Error::Binding)?,
                )?;
                recovered.archive_finalization = Some(ArchiveFinalization {
                    seal,
                    prepared: None,
                    _permit: build._permit,
                });
            }
        }
        if last {
            let finalization = recovered
                .archive_finalization
                .as_mut()
                .ok_or(Error::Binding)?;
            if defer_registration {
                // Finalize the private data while namespace writers are active.
                // Dropping membership leaves the cursor at this final page.
                finalization.prepare(connection, session, cancel)?;
                break;
            }
            let registered = super::archive_finalize::finalize_archive(
                connection,
                finalization,
                &mut recovered.claim,
                &recovered.pages,
                lease,
                policy,
                cancel,
                session,
                &page,
                membership.evidence(),
            )?;
            recovered.archive_finalization = None;
            if !registered {
                // Another archive of this kind committed while preflight was
                // parked. Rebuild against its newer head from durable state.
                drop(membership);
                recover_interrupted_archive(connection, recovered, lease, policy, cancel)?;
                return Ok(());
            }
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
