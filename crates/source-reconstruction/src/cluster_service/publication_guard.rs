use domain::{CaseId, DataSource};
use persistence_source::publication::StructurePublicationError;
use persistence_source::publication::StructurePublicationValidator;

pub type PublicationGuard<'a> =
    dyn Fn(persistence_sqlite::CaseReadView<'_>) -> Result<(), StructurePublicationError> + 'a;

pub(super) struct GuardedValidator<'a> {
    pub native: &'a dyn StructurePublicationValidator,
    pub guard: Option<&'a PublicationGuard<'a>>,
}

impl StructurePublicationValidator for GuardedValidator<'_> {
    fn validate(
        &self,
        connection: persistence_sqlite::CaseReadView<'_>,
        case_id: &CaseId,
        source: &DataSource,
        fingerprint: &str,
    ) -> Result<(), StructurePublicationError> {
        self.native
            .validate(connection, case_id, source, fingerprint)?;
        if let Some(guard) = self.guard {
            guard(connection)?;
        }
        Ok(())
    }
}
