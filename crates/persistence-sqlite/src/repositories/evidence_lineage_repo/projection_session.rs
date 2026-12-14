use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use rusqlite::{Connection, Transaction};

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
}

pub(super) struct SessionPage {
    owner: Rc<()>,
    sequence: u64,
}

pub struct InvestigationPageCommit<'connection> {
    connection: &'connection Connection,
    changes: u64,
    claim: ProjectionClaim,
    progress: ProjectionProgress,
    session: SessionPage,
    reset: bool,
}

pub enum ProjectionPageCommit<'connection> {
    Canonical(Box<ProjectionExecutionCache<'connection>>),
    Investigation(InvestigationPageCommit<'connection>),
}

pub struct InvestigationPage<'tx, 'connection> {
    transaction: &'tx Transaction<'connection>,
    claim: ProjectionClaim,
    changes: u64,
    session: SessionPage,
}

impl InvestigationPage<'_, '_> {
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

pub struct ProjectionSession<'connection> {
    connection: &'connection Connection,
    case_id: String,
    changes: u64,
    data_version: u64,
    limit: usize,
    caches: BTreeMap<String, ProjectionExecutionCache<'connection>>,
    registered: RegisteredReferences,
    identity: Rc<()>,
    sequence: u64,
    current: Option<ProjectionClaim>,
}

impl<'connection> ProjectionSession<'connection> {
    pub fn new(
        connection: &'connection Connection,
        case_id: &str,
        limit: usize,
        reference_bytes: usize,
    ) -> LineageRepoResult<Self> {
        if !connection.is_autocommit() || limit == 0 || reference_bytes == 0 {
            return Err(LineageRepoError::Invalid("projection session limits"));
        }
        super::storage::require_case(connection, case_id)?;
        Ok(Self {
            connection,
            case_id: case_id.into(),
            changes: connection.total_changes(),
            data_version: connection.pragma_query_value(None, "data_version", |row| row.get(0))?,
            limit,
            caches: BTreeMap::new(),
            registered: RegisteredReferences::new(reference_bytes),
            identity: Rc::new(()),
            sequence: 0,
            current: None,
        })
    }

    fn observe(
        &mut self,
        transaction: &Transaction<'connection>,
        claim: &ProjectionClaim,
    ) -> LineageRepoResult<SessionPage> {
        if !std::ptr::eq(self.connection, &**transaction) || claim.case_id != self.case_id {
            return Err(LineageRepoError::Binding("projection session owner"));
        }
        let version = transaction.pragma_query_value(None, "data_version", |row| row.get(0))?;
        if self.changes != transaction.total_changes() || self.data_version != version {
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

    pub fn authority<'tx>(
        &mut self,
        transaction: &'tx Transaction<'connection>,
        claim: &ProjectionClaim,
        now_ms: u64,
    ) -> LineageRepoResult<ProjectionExecutionAuthority<'tx, 'connection>> {
        let page = self.observe(transaction, claim)?;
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
        authority.session = Some(page);
        Ok(authority)
    }

    pub fn begin_investigation<'tx>(
        &mut self,
        transaction: &'tx Transaction<'connection>,
        claim: &ProjectionClaim,
        now_ms: u64,
    ) -> LineageRepoResult<InvestigationPage<'tx, 'connection>> {
        let session = self.observe(transaction, claim)?;
        self.require_investigation(transaction, claim, now_ms)?;
        Ok(InvestigationPage {
            transaction,
            claim: claim.clone(),
            changes: self.changes,
            session,
        })
    }

    fn require_investigation(
        &self,
        transaction: &Transaction<'connection>,
        claim: &ProjectionClaim,
        now_ms: u64,
    ) -> LineageRepoResult<()> {
        let intent = EvidenceLineageRepo::new(transaction)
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
        page: InvestigationPage<'_, 'connection>,
        progress: &ProjectionProgress,
        page_count: u64,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<ProjectionPageCommit<'connection>> {
        let transaction = page.transaction;
        let claim = &page.claim;
        if page_count == 0
            || progress.completed_items > page_count
            || (progress.cursor.is_none() != (progress.completed_items == page_count))
            || !Rc::ptr_eq(&self.identity, &page.session.owner)
            || self.sequence != page.session.sequence
        {
            return Err(LineageRepoError::Binding("investigation page checkpoint"));
        }
        let reset = transaction.total_changes() != page.changes;
        let repository = EvidenceLineageRepo::new(transaction);
        if progress.completed_items == page_count {
            repository.finish_projection_in_transaction(
                transaction,
                claim,
                progress,
                now_ms,
                None,
            )?;
        } else {
            repository.checkpoint_projection_in_transaction(
                transaction,
                claim,
                progress,
                now_ms,
                lease_ms,
            )?;
        }
        Ok(ProjectionPageCommit::Investigation(
            InvestigationPageCommit {
                connection: self.connection,
                changes: transaction.total_changes(),
                claim: claim.clone(),
                progress: progress.clone(),
                session: page.session,
                reset,
            },
        ))
    }

    pub fn commit(
        &mut self,
        transaction: Transaction<'connection>,
        page: ProjectionPageCommit<'connection>,
    ) -> LineageRepoResult<()> {
        let (connection, changes, claim, progress, identity) = match &page {
            ProjectionPageCommit::Canonical(cache) => (
                cache.connection,
                cache.changes,
                &cache.claim,
                &cache.progress,
                cache
                    .session
                    .as_ref()
                    .ok_or(LineageRepoError::Binding("projection session page"))?,
            ),
            ProjectionPageCommit::Investigation(page) => (
                page.connection,
                page.changes,
                &page.claim,
                &page.progress,
                &page.session,
            ),
        };
        if !std::ptr::eq(self.connection, connection)
            || !std::ptr::eq(connection, &*transaction)
            || changes != transaction.total_changes()
            || claim.case_id != self.case_id
            || !Rc::ptr_eq(&self.identity, &identity.owner)
            || self.sequence != identity.sequence
            || self.current.as_ref() != Some(claim)
        {
            return Err(LineageRepoError::Binding("projection page commit"));
        }
        let intent = EvidenceLineageRepo::new(&transaction)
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
            || matches!(&page, ProjectionPageCommit::Canonical(cache) if cache.manifest_sha256 != intent.manifest_sha256)
        {
            return Err(LineageRepoError::Binding("projection page commit state"));
        }
        transaction.commit()?;
        self.changes = changes;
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
        Ok(())
    }
}
