use std::{path::Path, sync::atomic::AtomicBool};

use domain::{structure::StructureBootstrapDefinition, CaseId};
use persistence_sqlite::CaseReadAccess;

use super::{IntakePublicationGuard, StructureIntakeExecution, StructureIntakeServiceError};

#[derive(Clone, Copy)]
pub(super) struct ExecutionContext<'a> {
    pub case_root: &'a Path,
    pub active_case_id: &'a CaseId,
    pub definition: &'a StructureBootstrapDefinition,
    pub owner_id: &'a str,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
    pub validate_publication: Option<&'a IntakePublicationGuard<'a>>,
}

impl<'a, S: CaseReadAccess + ?Sized> StructureIntakeExecution<'a, S> {
    pub fn reborrow(&mut self) -> StructureIntakeExecution<'_, S> {
        self.context().bind(&mut *self.connection)
    }

    pub(super) fn context(&self) -> ExecutionContext<'a> {
        ExecutionContext {
            case_root: self.case_root,
            active_case_id: self.active_case_id,
            definition: self.definition,
            owner_id: self.owner_id,
            cancel: self.cancel,
            deadline_unix_ms: self.deadline_unix_ms,
            validate_publication: self.validate_publication,
        }
    }
}

impl<'context> ExecutionContext<'context> {
    pub fn bind<'a, S: CaseReadAccess + ?Sized>(
        self,
        connection: &'a mut S,
    ) -> StructureIntakeExecution<'a, S>
    where
        'context: 'a,
    {
        StructureIntakeExecution {
            connection,
            case_root: self.case_root,
            active_case_id: self.active_case_id,
            definition: self.definition,
            owner_id: self.owner_id,
            cancel: self.cancel,
            deadline_unix_ms: self.deadline_unix_ms,
            validate_publication: self.validate_publication,
        }
    }
}

impl From<std::io::Error> for StructureIntakeServiceError {
    fn from(error: std::io::Error) -> Self {
        super::capture::snapshot_io(error)
    }
}
