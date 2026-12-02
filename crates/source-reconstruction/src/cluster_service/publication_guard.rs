use domain::{CaseId, DataSource};
use persistence_source::publication::catalog_publication::{
    StructurePublicationError, StructurePublicationValidator,
};

pub type PublicationGuard<'a> =
    dyn Fn(&rusqlite::Connection) -> Result<(), StructurePublicationError> + 'a;

pub(super) struct GuardedValidator<'a> {
    pub native: &'a dyn StructurePublicationValidator,
    pub guard: Option<&'a PublicationGuard<'a>>,
}

impl StructurePublicationValidator for GuardedValidator<'_> {
    fn validate(
        &self,
        connection: &rusqlite::Connection,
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
