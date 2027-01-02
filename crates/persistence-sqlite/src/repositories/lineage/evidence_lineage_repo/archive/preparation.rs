use std::{sync::atomic::AtomicBool, time::Instant};

use super::{
    ArchiveRecordVerification, ArchiveSeal, ArchiveWorkRunner, LineageRepoError, LineageRepoResult,
    PreparedArchiveHistory, PreparedArchiveRegistration, SerialArchiveWorkRunner,
    SourceHistoryScope, VerifiedArchive,
};

pub struct ArchiveRegistrationPreparation {
    pub(super) case_root: std::path::PathBuf,
    pub(super) seal: ArchiveSeal,
    pub(super) verification: Box<dyn ArchiveRecordVerification>,
    pub(super) verified: Option<VerifiedArchive>,
    pub(super) processing: Option<Processing>,
}

pub(super) struct Processing {
    pub(super) history: PreparedArchiveHistory,
    pub(super) source_scope: SourceHistoryScope,
}

impl ArchiveRegistrationPreparation {
    pub fn advance(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> LineageRepoResult<bool> {
        self.advance_with_runner(cancel, until, &SerialArchiveWorkRunner)
    }

    pub fn advance_with_runner(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        runner: &dyn ArchiveWorkRunner,
    ) -> LineageRepoResult<bool> {
        if self.verified.is_some() {
            return Ok(true);
        }
        self.verified = self
            .verification
            .advance_with_runner(cancel, until, runner)?;
        Ok(self.verified.is_some())
    }

    pub fn finish(self) -> LineageRepoResult<PreparedArchiveRegistration> {
        let verified = self
            .verified
            .ok_or(LineageRepoError::Binding("incomplete archive registration"))?;
        let (validation, lookup) = match (self.processing, verified.processing) {
            (Some(done), Some(records)) => (Some((records, done.source_scope)), Some(done.history)),
            (None, None) if self.seal.kind == "namespace" => (None, None),
            _ => return Err(LineageRepoError::Binding("archive verification type")),
        };
        Ok(PreparedArchiveRegistration {
            case_root: self.case_root,
            seal: self.seal,
            proof: verified.proof,
            validation,
            lookup,
        })
    }
}
