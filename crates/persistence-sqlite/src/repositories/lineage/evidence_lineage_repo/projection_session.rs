use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use rusqlite::Transaction;

use super::{
    projection_registration::RegisteredReferences, EvidenceLineageRepo, LineageRepoError,
    LineageRepoResult, ProjectionClaim, ProjectionExecutionAuthority, ProjectionExecutionCache,
    ProjectionProgress, ProjectionState,
};

pub const NATIVE_INVESTIGATION_PROJECTION: &str = "native-investigation-v1";

#[derive(Default)]
pub(super) struct ProjectionEffects {
    pub outputs: BTreeSet<String>,
    pub reset: bool,
    pub incomplete_write: bool,
}

pub(super) struct SessionPage {
    owner: Rc<()>,
    sequence: u64,
}

pub struct InvestigationPageCommit {
    owner_identity: u64,
    changes: u64,
    claim: ProjectionClaim,
    progress: ProjectionProgress,
    session: SessionPage,
    reset: bool,
}

pub enum ProjectionPageCommit {
    Canonical(Box<ProjectionExecutionCache>),
    Investigation(InvestigationPageCommit),
}

pub struct InvestigationPage<'tx, 'connection> {
    transaction: &'tx Transaction<'connection>,
    owner_identity: u64,
    claim: ProjectionClaim,
    changes: u64,
    session: SessionPage,
}

impl InvestigationPage<'_, '_> {
    pub fn register_archive(
        &mut self,
        canonical_intent: &str,
        source: &domain::structure::SourceRevisionRef,
    ) -> LineageRepoResult<()> {
        super::reference_validation::require_current(self.transaction, source)?;
        let environment = format!("source:{}@{}", source.source_id, source.revision);
        super::investigation_links::ensure_environment(self.transaction, source, &environment)?;
        self.transaction.execute(
            "INSERT INTO lineage_investigation_archives(case_id,intent_id,canonical_intent,environment_id,source_id)
              VALUES(?1,?2,?3,?4,?5)",
            rusqlite::params![self.claim.case_id,self.claim.intent_id,canonical_intent,environment,source.source_id])?;
        Ok(())
    }

    pub fn project_analysis(
        &mut self,
        subject: &domain::evidence_lineage::EvidenceRef,
    ) -> LineageRepoResult<()> {
        if subject.case_id() != self.claim.case_id {
            return Err(LineageRepoError::Binding("investigation subject"));
        }
        self.changes += super::investigation_links::project(self.transaction, subject)?;
        Ok(())
    }
}

pub struct ProjectionSession {
    pub lease_duration_ms: std::num::NonZeroU32,
    owner_identity: u64,
    case_id: String,
    changes: u64,
    data_version: u64,
    limit: usize,
    caches: BTreeMap<String, ProjectionExecutionCache>,
    registered: RegisteredReferences,
    identity: Rc<()>,
    sequence: u64,
    current: Option<ProjectionClaim>,
    archive_reader: Option<Box<dyn super::archive::ArchiveRead>>,
    archives: super::archive::ProjectionArchives,
}

impl ProjectionSession {
    pub const DEFAULT_LEASE_MS: std::num::NonZeroU32 =
        std::num::NonZeroU32::new(300_000).expect("non-zero default lease duration");

    pub fn new(
        session: &crate::CaseWriteSession,
        case_id: &str,
        limit: usize,
        reference_bytes: usize,
    ) -> LineageRepoResult<Self> {
        let connection = crate::session::write_conn(session);
        if !connection.is_autocommit() || limit == 0 || reference_bytes == 0 {
            return Err(LineageRepoError::Invalid("projection session limits"));
        }
        super::storage::require_case(connection, case_id)?;
        Ok(Self {
            lease_duration_ms: Self::DEFAULT_LEASE_MS,
            owner_identity: session.identity(),
            case_id: case_id.into(),
            changes: connection.total_changes(),
            data_version: connection.pragma_query_value(None, "data_version", |row| row.get(0))?,
            limit,
            caches: BTreeMap::new(),
            registered: RegisteredReferences::new(reference_bytes),
            identity: Rc::new(()),
            sequence: 0,
            current: None,
            archive_reader: None,
            archives: Default::default(),
        })
    }

    pub fn prepare_assertion_history(
        &mut self,
        session: &crate::CaseWriteSession,
        registrations: Vec<super::archive::Registration>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<Box<dyn super::archive::HistoricalAssertionLookup>> {
        self.archive_reader_for(session)?
            .prepare_assertion_history(registrations, cancel)
    }

    pub(super) fn archive_reader_for(
        &mut self,
        session: &crate::CaseWriteSession,
    ) -> LineageRepoResult<&dyn super::archive::ArchiveRead> {
        let conn = crate::session::write_conn(session);
        if self.owner_identity != session.identity() || !conn.is_autocommit() {
            return Err(LineageRepoError::Binding("archive preparation session"));
        }
        if self.archive_reader.is_none() {
            self.archive_reader = Some(super::archive::open_reader(conn)?);
        }
        Ok(self
            .archive_reader
            .as_deref()
            .expect("initialized archive reader"))
    }

    pub fn advance_archive_lookup(
        &mut self,
        session: &crate::CaseWriteSession,
        cancel: &std::sync::atomic::AtomicBool,
        until: std::time::Instant,
    ) -> LineageRepoResult<bool> {
        let registrations = self.archive_registrations(session)?;
        self.archive_reader_for(session)?
            .advance_lookup(&registrations, cancel, until)
    }

    pub(super) fn archive_registrations(
        &mut self,
        session: &crate::CaseWriteSession,
    ) -> LineageRepoResult<Rc<Vec<super::archive::Registration>>> {
        if self.owner_identity != session.identity()
            || !crate::session::write_conn(session).is_autocommit()
        {
            return Err(LineageRepoError::Binding("archive preparation session"));
        }
        self.archives.current(session, &self.case_id)
    }

    pub fn start_archive_registration(
        &mut self,
        session: &crate::CaseWriteSession,
        seal: super::archive::ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<super::archive::ArchiveRegistrationPreparation> {
        let conn = crate::session::write_conn(session);
        if self.owner_identity != session.identity() || !conn.is_autocommit() {
            return Err(LineageRepoError::Binding("archive preparation session"));
        }
        let case = self.case_id.clone();
        let reader = self.archive_reader_for(session)?;
        EvidenceLineageRepo::new(session).start_archive_registration(&case, seal, cancel, reader)
    }

    fn observe(
        &mut self,
        transaction: &Transaction<'_>,
        owner_identity: u64,
        claim: &ProjectionClaim,
    ) -> LineageRepoResult<SessionPage> {
        if self.owner_identity != owner_identity || claim.case_id != self.case_id {
            return Err(LineageRepoError::Binding("projection session owner"));
        }
        let version = transaction.pragma_query_value(None, "data_version", |row| row.get(0))?;
        if self.changes != transaction.total_changes() || self.data_version != version {
            tracing::trace!(
                target: "meow_import_postprocess",
                stage = "lineageProjectionSessionInvalidated",
                same_connection_changes = self.changes != transaction.total_changes(),
                other_connection_changes = self.data_version != version,
                invalidated_projections = self.caches.len(),
                "lineage projection session discarded stale proofs"
            );
            self.caches.clear();
            self.registered.clear();
        }
        self.changes = transaction.total_changes();
        self.data_version = version;
        self.sequence += 1;
        self.current = Some(claim.clone());
        Ok(self.page_identity())
    }

    fn page_identity(&self) -> SessionPage {
        SessionPage {
            owner: Rc::clone(&self.identity),
            sequence: self.sequence,
        }
    }

    pub fn authority<'tx, 'connection>(
        &mut self,
        transaction: &'tx crate::CaseWriteTx<'connection>,
        claim: &ProjectionClaim,
        now_ms: u64,
    ) -> LineageRepoResult<ProjectionExecutionAuthority<'tx, 'connection>> {
        let page = self.observe(
            transaction.transaction(),
            transaction.owner_identity(),
            claim,
        )?;
        let cache = self.caches.remove(&claim.intent_id).map(|mut cache| {
            cache.rebase(self.changes, self.data_version);
            cache
        });
        let mut authority = EvidenceLineageRepo::new(transaction).projection_execution_authority(
            transaction,
            claim,
            now_ms,
            cache,
        )?;
        authority.validation.registered = self.registered.take();
        authority.validation.start_timing();
        authority.session = Some(page);
        Ok(authority)
    }

    pub fn begin_investigation<'tx, 'connection>(
        &mut self,
        transaction: &'tx crate::CaseWriteTx<'connection>,
        claim: &ProjectionClaim,
        now_ms: u64,
    ) -> LineageRepoResult<InvestigationPage<'tx, 'connection>> {
        let session = self.observe(
            transaction.transaction(),
            transaction.owner_identity(),
            claim,
        )?;
        self.require_investigation(transaction.transaction(), claim, now_ms)?;
        Ok(InvestigationPage {
            transaction: transaction.transaction(),
            owner_identity: transaction.owner_identity(),
            claim: claim.clone(),
            changes: self.changes,
            session,
        })
    }

    fn require_investigation(
        &self,
        transaction: &Transaction<'_>,
        claim: &ProjectionClaim,
        now_ms: u64,
    ) -> LineageRepoResult<()> {
        let intent = EvidenceLineageRepo::<crate::ReadWrite>::from_conn(transaction)
            .projection_intent(&claim.case_id, &claim.intent_id)?
            .ok_or(LineageRepoError::NotFound("investigation projection"))?;
        if intent.projection != NATIVE_INVESTIGATION_PROJECTION
            || intent.state != ProjectionState::Running
            || intent.claim.as_ref() != Some(claim)
            || intent.lease_until_ms.is_none_or(|lease| lease <= now_ms)
        {
            return Err(LineageRepoError::LostProjectionOwner);
        }
        let canonical: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM lineage_projection_intents
             WHERE case_id=?1 AND assertion_version_id=?2 AND projection=?3 AND state='completed'
             AND manifest_sha256=?4)",
            rusqlite::params![
                claim.case_id,
                intent.assertion_version_id,
                super::NATIVE_EXECUTION_PROJECTION,
                intent.manifest_sha256
            ],
            |row| row.get(0),
        )?;
        if !canonical {
            return Err(LineageRepoError::Binding(
                "investigation canonical projection",
            ));
        }
        Ok(())
    }

    pub fn complete_investigation(
        &self,
        page: InvestigationPage<'_, '_>,
        progress: &ProjectionProgress,
        page_count: u64,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<ProjectionPageCommit> {
        let transaction = page.transaction;
        let claim = &page.claim;
        if page_count == 0
            || progress.completed_items > page_count
            || (progress.cursor.is_none() != (progress.completed_items == page_count))
            || self.owner_identity != page.owner_identity
            || !Rc::ptr_eq(&self.identity, &page.session.owner)
            || self.sequence != page.session.sequence
        {
            return Err(LineageRepoError::Binding("investigation page checkpoint"));
        }
        let reset = transaction.total_changes() != page.changes;
        let repository = EvidenceLineageRepo::<crate::ReadWrite>::from_conn(transaction);
        if progress.completed_items == page_count {
            repository.finish_projection_in_transaction_raw(
                transaction,
                claim,
                progress,
                now_ms,
                None,
            )?;
        } else {
            repository.checkpoint_projection_in_transaction_raw(
                transaction,
                claim,
                progress,
                now_ms,
                lease_ms,
            )?;
        }
        Ok(ProjectionPageCommit::Investigation(
            InvestigationPageCommit {
                owner_identity: self.owner_identity,
                changes: transaction.total_changes(),
                claim: claim.clone(),
                progress: progress.clone(),
                session: page.session,
                reset,
            },
        ))
    }

    /// Runs a projection page transaction and admits its cache only after commit succeeds.
    pub fn commit<E>(
        &mut self,
        session: &mut crate::CaseWriteSession,
        operation: impl FnOnce(&mut Self, &crate::CaseWriteTx<'_>) -> Result<ProjectionPageCommit, E>,
    ) -> Result<(), E>
    where
        E: From<crate::DbError> + From<LineageRepoError>,
    {
        if session.identity() != self.owner_identity {
            return Err(E::from(LineageRepoError::Binding(
                "projection session owner",
            )));
        }
        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let start = profile.then(std::time::Instant::now);
        let mut entered = None;
        let mut validated = None;
        let mut returned_ok = false;
        let mut validation_ns = None;
        let result = session.with_immediate_tx(|transaction| {
            entered = profile.then(std::time::Instant::now);
            let result = operation(self, transaction).and_then(|page| {
                let start_validation = profile.then(std::time::Instant::now);
                let check = self.validate_commit(transaction, &page).map_err(E::from);
                validation_ns = start_validation.map(|at| projection_ns(at.elapsed()));
                check.map(|()| page)
            });
            returned_ok = result.is_ok();
            validated = profile.then(std::time::Instant::now);
            result
        });
        if let Some(start) = start {
            let finished = std::time::Instant::now();
            tracing::trace!(
                target: "meow_import_postprocess",
                stage = "lineageSqliteTransaction",
                succeeded = result.is_ok(),
                begin_ns = projection_ns(entered.unwrap_or(finished).duration_since(start)),
                body_ns = ?entered.zip(validated).map(|(from, to)| projection_ns(to.duration_since(from))),
                validation_ns = ?validation_ns,
                // The session wrapper owns tx.commit(); this interval includes its return overhead.
                commit_tail_ns = ?validated.filter(|_| returned_ok).map(|at| projection_ns(finished.duration_since(at))),
                // Failed attempts may include rollback or waiting and are excluded from successful hold averages.
                lock_interval_ns = ?entered.filter(|_| result.is_ok()).map(|at| projection_ns(finished.duration_since(at))),
                "lineage SQLite transaction finished"
            );
        }
        let page = result?;
        self.apply_commit(page);
        Ok(())
    }

    fn validate_commit(
        &self,
        transaction: &crate::CaseWriteTx<'_>,
        page: &ProjectionPageCommit,
    ) -> LineageRepoResult<()> {
        let owner_identity = transaction.owner_identity();
        let transaction = transaction.transaction();
        let (page_owner, changes, claim, progress, identity) = match page {
            ProjectionPageCommit::Canonical(cache) => (
                cache.owner_identity,
                cache.changes,
                &cache.claim,
                &cache.progress,
                cache
                    .session
                    .as_ref()
                    .ok_or(LineageRepoError::Binding("projection session page"))?,
            ),
            ProjectionPageCommit::Investigation(page) => (
                page.owner_identity,
                page.changes,
                &page.claim,
                &page.progress,
                &page.session,
            ),
        };
        if self.owner_identity != page_owner
            || owner_identity != page_owner
            || changes != transaction.total_changes()
            || claim.case_id != self.case_id
            || !Rc::ptr_eq(&self.identity, &identity.owner)
            || self.sequence != identity.sequence
            || self.current.as_ref() != Some(claim)
        {
            return Err(LineageRepoError::Binding("projection page commit"));
        }
        let intent = EvidenceLineageRepo::<crate::ReadOnly>::from_conn(transaction)
            .projection_intent(&claim.case_id, &claim.intent_id)?
            .ok_or(LineageRepoError::NotFound("projection page commit"))?;
        if intent.claim.as_ref() != Some(claim)
            || intent.progress != *progress
            || intent.state
                != if progress.cursor.is_none() {
                    ProjectionState::Completed
                } else {
                    ProjectionState::Running
                }
            || matches!(page, ProjectionPageCommit::Canonical(cache) if cache.manifest_sha256 != intent.manifest_sha256)
        {
            return Err(LineageRepoError::Binding("projection page commit state"));
        }
        Ok(())
    }

    fn apply_commit(&mut self, page: ProjectionPageCommit) {
        self.changes = match &page {
            ProjectionPageCommit::Canonical(cache) => cache.changes,
            ProjectionPageCommit::Investigation(page) => page.changes,
        };
        self.current = None;
        let reset = match &page {
            ProjectionPageCommit::Canonical(cache) => cache.effects.reset,
            ProjectionPageCommit::Investigation(page) => page.reset,
        };
        if reset {
            self.caches.clear();
            self.registered.clear();
        } else if let ProjectionPageCommit::Canonical(mut cache) = page {
            for stored in self.caches.values_mut() {
                for output in &cache.effects.outputs {
                    stored.validation.invalidate_output_id(output);
                }
            }
            self.registered = cache.validation.registered.take();
            if cache.progress.cursor.is_some() {
                if self.caches.len() == self.limit {
                    self.caches.pop_first();
                }
                self.caches.insert(cache.claim.intent_id.clone(), *cache);
            }
        }
    }
}

fn projection_ns(elapsed: std::time::Duration) -> u64 {
    elapsed.as_nanos().try_into().unwrap_or(u64::MAX)
}
