use std::rc::Rc;

use super::super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ProjectionSession};
use super::{
    ArchiveRead, ArchiveRegistrationPreparation, ArchiveSeal, HistoricalAssertionLookup,
    Registration,
};

impl ProjectionSession {
    pub fn prepare_assertion_history(
        &mut self,
        session: &crate::CaseWriteSession,
        registrations: Vec<Registration>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<Box<dyn HistoricalAssertionLookup>> {
        self.archive_reader_for(session)?
            .prepare_assertion_history(registrations, cancel)
    }

    pub fn archive_reader_for(
        &mut self,
        session: &crate::CaseWriteSession,
    ) -> LineageRepoResult<&dyn ArchiveRead> {
        let conn = crate::session::write_conn(session);
        if self.owner_identity != session.identity() || !conn.is_autocommit() {
            return Err(LineageRepoError::Binding("archive preparation session"));
        }
        if self.archive_reader.is_none() {
            self.archive_reader = Some(super::open_reader(conn)?);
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

    pub fn advance_source_archive_lookup(
        &mut self,
        session: &crate::CaseWriteSession,
        source: &domain::structure::SourceRevisionRef,
        kind: Option<&str>,
        through: u64,
        cancel: &std::sync::atomic::AtomicBool,
        until: std::time::Instant,
    ) -> LineageRepoResult<bool> {
        let case = self.case_id.clone();
        let registrations: Vec<_> = EvidenceLineageRepo::new(session)
            .archives_for_source(&case, &source.source_id, source.revision, through)?
            .into_iter()
            .filter(|entry| kind.is_none_or(|k| entry.seal.kind == k))
            .collect();
        self.archive_reader_for(session)?
            .advance_scoped_lookup(&registrations, cancel, until)
    }

    pub(in super::super) fn archive_registrations(
        &mut self,
        session: &crate::CaseWriteSession,
    ) -> LineageRepoResult<Rc<Vec<Registration>>> {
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
        seal: ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<ArchiveRegistrationPreparation> {
        let conn = crate::session::write_conn(session);
        if self.owner_identity != session.identity() || !conn.is_autocommit() {
            return Err(LineageRepoError::Binding("archive preparation session"));
        }
        let case = self.case_id.clone();
        let reader = self.archive_reader_for(session)?;
        EvidenceLineageRepo::new(session).start_archive_registration(&case, seal, cancel, reader)
    }
}
