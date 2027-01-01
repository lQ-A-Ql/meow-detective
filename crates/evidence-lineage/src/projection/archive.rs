use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use domain::structure::StructureResourcePolicy;
use persistence_source::{ArchiveWriter, ARCHIVE_HISTORY_FILTER_BYTES};
use persistence_sqlite::repositories::{
    EvidenceLineageRepo, LineageArchiveRecord as NativeRecord, PreparedSnapshotPage,
    ProjectionProgress, ProjectionSession, SnapshotProjectionEvidence, VerifiedLineagePage,
};
use persistence_sqlite::CaseWriteSession;
use source_kernel::resources::{current_pool, ResourcePermit, Resources};

use super::super::{
    LineageManifest, LineageOrigin, LineagePublicationError as Error,
    LineagePublicationResult as Result, RecoveredLineage,
};
use super::{claim, load_current_page, measure_wall, now_ms, ProjectionLease};

mod history;
use history::HistoryBatch;

const ARCHIVE_QUANTUM: Duration = Duration::from_millis(25);

pub(in super::super) struct ArchivePage {
    verified: VerifiedLineagePage,
    membership: PreparedSnapshotPage,
    remaining: usize,
    history: Option<HistoryBatch>,
    _permit: Option<ResourcePermit>,
}

impl ArchivePage {
    fn load(recovered: &mut RecoveredLineage, cancel: &AtomicBool) -> Result<Self> {
        let cursor = recovered.next.clone().ok_or(Error::Binding)?;
        let (verified, _, permit) = load_current_page(recovered, &cursor, cancel)?;
        let membership = recovered
            .snapshot
            .as_ref()
            .ok_or(Error::Binding)?
            .prepare_page(&verified)?;
        Ok(Self {
            remaining: verified.page().facts.len(),
            history: None,
            verified,
            membership,
            _permit: permit,
        })
    }
}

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
    previous: Option<Box<dyn persistence_sqlite::repositories::HistoricalAssertionLookup>>,
    object_version: Option<domain::structure::StorageObjectVersion>,
    _permit: ResourcePermit,
}

pub(in super::super) struct ArchiveFinalization {
    pub(super) seal: persistence_sqlite::repositories::ArchiveSeal,
    pub(super) prepared: Option<persistence_sqlite::repositories::PreparedArchiveRegistration>,
    preparation: Option<Box<persistence_sqlite::repositories::ArchiveRegistrationPreparation>>,
    refresh: bool,
    _permit: ResourcePermit,
}

impl ArchiveFinalization {
    fn prepare(
        &mut self,
        connection: &CaseWriteSession,
        session: &mut ProjectionSession,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        let outcome = if self.refresh {
            let prepared = self.prepared.as_mut().ok_or(Error::Binding)?;
            prepared
                .refresh_lookup(
                    session,
                    connection,
                    cancel,
                    until.unwrap_or_else(|| Instant::now() + ARCHIVE_QUANTUM),
                )
                .map_err(Error::from)
        } else {
            self.advance_preparation(connection, session, cancel, until)
        };
        match outcome {
            Err(Error::Repository(
                persistence_sqlite::repositories::LineageRepoError::ArchiveHistoryChanged,
            )) => {
                self.preparation = None;
                self.prepared = None;
                self.refresh = false;
                Ok(false)
            }
            Ok(true) => {
                self.refresh = false;
                Ok(true)
            }
            other => other,
        }
    }

    fn advance_preparation(
        &mut self,
        connection: &CaseWriteSession,
        session: &mut ProjectionSession,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        if self.preparation.is_none() {
            if let Some(end) = until.filter(|_| self.seal.kind == "native-processing") {
                if !measure_wall("lineageArchiveLookupTurn", || {
                    session.advance_archive_lookup(connection, cancel, end)
                })? {
                    return Ok(false);
                }
            }
            self.preparation = Some(Box::new(measure_wall("lineageArchiveStart", || {
                session.start_archive_registration(connection, self.seal.clone(), cancel)
            })?));
        }
        let preparation = self.preparation.as_mut().ok_or(Error::Binding)?;
        let done = measure_wall("lineageArchiveVerify", || {
            preparation.advance(cancel, until)
        })?;
        if done {
            self.prepared = Some(self.preparation.take().ok_or(Error::Binding)?.finish()?);
        }
        Ok(done)
    }

    pub(super) fn is_prepared(&self) -> bool {
        self.prepared.is_some() && !self.refresh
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
    fn seal(self, manifest: &LineageManifest) -> Result<ArchiveFinalization> {
        let kind = kind(manifest).ok_or(Error::Binding)?;
        let seal = measure_wall("lineageArchiveSealTurn", || {
            self.writer.seal(&manifest.binding.receipt, kind)
        })?;
        Ok(ArchiveFinalization {
            seal,
            prepared: None,
            preparation: None,
            refresh: false,
            _permit: self._permit,
        })
    }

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

    #[allow(clippy::too_many_arguments)]
    fn append_chunk(
        &mut self,
        connection: &CaseWriteSession,
        manifest: &LineageManifest,
        current: &mut ArchivePage,
        snapshot: &mut SnapshotProjectionEvidence,
        cancel: &AtomicBool,
        policy: &StructureResourcePolicy,
        until: Option<Instant>,
    ) -> Result<()> {
        let verified = &current.verified;
        let remaining = &mut current.remaining;
        let membership = snapshot.resume_page(&mut current.membership)?;
        let evidence = membership.evidence();
        let repo = EvidenceLineageRepo::new(connection);
        let page = verified.page();
        if current.history.is_none() {
            current.history = Some(measure_wall("lineageArchiveHistoryBatch", || {
                HistoryBatch::prepare(verified, *remaining, self.previous.as_deref())
            })?);
        }
        let history = current.history.as_ref().ok_or(Error::Binding)?;
        while *remaining > history.start {
            evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
            let pos = *remaining - 1;
            // The single summary fact is the target/analysis receipt used by ordinary reports.
            if page.index == 0 && pos == 0 {
                *remaining = 0;
                break;
            }
            let fact = &page.facts[pos];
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
                |index, key| history.get(index, key),
            )?;
            *remaining = pos;
            if expired(until) {
                break;
            }
        }
        if *remaining == history.start {
            current.history = None;
        }
        if *remaining == 0 {
            self.writer.complete_page()?;
        }
        Ok(())
    }
}

fn expired(until: Option<Instant>) -> bool {
    until.is_some_and(|end| Instant::now() >= end)
}

fn begin_archive(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
    session: &mut ProjectionSession,
) -> Result<()> {
    if recovered.archive.is_some() || recovered.archive_finalization.is_some() {
        return Ok(());
    }
    if recovered.completed_pages != 0 || recovered.archive_page.is_some() {
        recover_interrupted_archive(connection, recovered, lease, policy, cancel)?;
    }
    if recovered.claim.is_none() && !claim(connection, recovered, lease)? {
        return Err(Error::Binding);
    }
    recovered.archive = Some(ArchiveBuild::start(connection, session, recovered, cancel)?);
    Ok(())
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
    one_turn: bool,
) -> Result<bool> {
    let until = one_turn.then(|| Instant::now() + ARCHIVE_QUANTUM);
    begin_archive(connection, recovered, lease, policy, cancel, session)?;
    if expired(until) {
        return Ok(false);
    }
    for _ in 0..limit.unwrap_or(u32::MAX) {
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        if recovered.archive_page.is_none() {
            recovered.archive_page = Some(ArchivePage::load(recovered, cancel)?);
        }
        let current = recovered.archive_page.as_mut().ok_or(Error::Binding)?;
        let manifest = &recovered.pages.manifest;
        let snapshot = recovered.snapshot.as_mut().ok_or(Error::Binding)?;
        let last = current.verified.page().previous.is_none();
        if let Some(build) = recovered.archive.as_mut() {
            while current.remaining != 0 {
                if expired(until) {
                    return Ok(false);
                }
                measure_wall("lineageArchiveChunk", || {
                    build.append_chunk(
                        connection, manifest, current, snapshot, cancel, policy, until,
                    )
                })?;
            }
            if last {
                let build = recovered.archive.take().ok_or(Error::Binding)?;
                recovered.archive_finalization = Some(build.seal(manifest)?);
                if one_turn {
                    return Ok(false);
                }
            }
        }
        let membership = snapshot.resume_page(&mut current.membership)?;
        let page = &current.verified;
        if last {
            let finalization = recovered
                .archive_finalization
                .as_mut()
                .ok_or(Error::Binding)?;
            if !finalization.is_prepared()
                && (!finalization.prepare(connection, session, cancel, until)? || one_turn)
            {
                return Ok(false);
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
                page,
                membership.evidence(),
            )?;
            match registered {
                super::archive_finalize::Registration::Committed => {}
                super::archive_finalize::Registration::Refresh => {
                    finalization.refresh = true;
                    return Ok(false);
                }
                super::archive_finalize::Registration::Rebuild => {
                    drop(membership);
                    recover_interrupted_archive(connection, recovered, lease, policy, cancel)?;
                    return Ok(false);
                }
            }
            recovered.archive_finalization = None;
        }
        membership.committed();
        recovered.next = page.page().previous.clone();
        recovered.archive_page = None;
        recovered.completed_pages += 1;
        if recovered.next.is_none() || expired(until) {
            break;
        }
    }
    Ok(false)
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
