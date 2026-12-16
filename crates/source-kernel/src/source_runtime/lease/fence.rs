use std::io;

use persistence_source::SourceWriteSession;
use persistence_sqlite::{CaseWriteSession, DbError};

use super::SourcePublicationLease;
use crate::source_runtime::publication_guard::SourcePublicationGuard;

impl SourcePublicationLease {
    fn abort_publication(&self) -> bool {
        self.validate_epoch().is_err()
            || self
                .factory
                .as_ref()
                .is_some_and(|factory| factory.validate_snapshot().is_err())
    }

    pub fn with_case_fence<T, E>(
        &self,
        session: &mut CaseWriteSession,
        operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let lease = self.clone();
        session.with_commit_fence(move || lease.abort_publication(), operation)
    }

    pub fn with_source_fence<T, E>(
        &self,
        session: &mut SourceWriteSession,
        operation: impl FnOnce(&mut SourceWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let lease = self.clone();
        session.with_commit_fence(move || lease.abort_publication(), operation)
    }

    pub fn with_case_failure_fence<T, E>(
        &self,
        session: &mut CaseWriteSession,
        operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let lease = self.clone();
        session.with_commit_fence(move || !lease.owns_failure_state(), operation)
    }

    pub fn with_source_failure_fence<T, E>(
        &self,
        session: &mut SourceWriteSession,
        operation: impl FnOnce(&mut SourceWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let lease = self.clone();
        session.with_commit_fence(move || !lease.owns_failure_state(), operation)
    }

    pub fn with_case_guards<T, E>(
        &self,
        session: &mut CaseWriteSession,
        guards: Vec<SourcePublicationGuard>,
        operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError> + From<io::Error>,
    {
        self.validate()?;
        validate_guards(&guards)?;
        if guards
            .iter()
            .any(|guard| guard.source().case_id != self.case_id)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "publication guards belong to another case",
            )
            .into());
        }
        let lease = self.clone();
        session.with_commit_fence(
            move || {
                lease.abort_publication()
                    || guards.iter().any(|guard| guard.validate_epoch().is_err())
            },
            operation,
        )
    }

    pub fn with_source_guards<T, E>(
        &self,
        session: &mut SourceWriteSession,
        guards: Vec<SourcePublicationGuard>,
        operation: impl FnOnce(&mut SourceWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError> + From<io::Error>,
    {
        self.validate()?;
        validate_guards(&guards)?;
        if guards
            .iter()
            .any(|guard| guard.source().case_id != self.case_id)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "publication guards belong to another case",
            )
            .into());
        }
        let lease = self.clone();
        session.with_commit_fence(
            move || {
                lease.abort_publication()
                    || guards.iter().any(|guard| guard.validate_epoch().is_err())
            },
            operation,
        )
    }
}

/// Scopes publication checks over the persistence owner's commit operation.
///
/// Predicates preserve physical metadata checks and never re-enter SQLite.
pub struct SourcePublicationFence;

impl SourcePublicationFence {
    pub fn with_case_guards<T, E>(
        session: &mut CaseWriteSession,
        guards: Vec<SourcePublicationGuard>,
        operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError> + From<io::Error>,
    {
        validate_guards(&guards)?;
        session.with_commit_fence(
            move || guards.iter().any(|guard| guard.validate_epoch().is_err()),
            operation,
        )
    }

    pub fn with_source_guards<T, E>(
        session: &mut SourceWriteSession,
        guards: Vec<SourcePublicationGuard>,
        operation: impl FnOnce(&mut SourceWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError> + From<io::Error>,
    {
        validate_guards(&guards)?;
        session.with_commit_fence(
            move || guards.iter().any(|guard| guard.validate_epoch().is_err()),
            operation,
        )
    }
}

fn validate_guards(guards: &[SourcePublicationGuard]) -> io::Result<()> {
    let Some(first) = guards.first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "publication requires input guards",
        ));
    };
    for guard in guards {
        if guard.source().case_id != first.source().case_id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "publication guards belong to different cases",
            ));
        }
        guard.validate()?;
    }
    Ok(())
}
