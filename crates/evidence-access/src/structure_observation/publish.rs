use persistence_sqlite::repositories::ObservationState;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::repositories::StructureObservationRepo;

use super::{PreparedSourceObservations, StructureObservationError};

impl PreparedSourceObservations {
    pub fn publish_in_transaction(
        &self,
        transaction: &persistence_sqlite::CaseWriteTx<'_>,
    ) -> Result<(), StructureObservationError> {
        SourceRevisionRepo::new(transaction).require_current(&self.source)?;
        let observations = StructureObservationRepo::new(transaction);
        for index in &self.indexes {
            observations.insert(&self.case_id.0, index, ObservationState::Published)?;
        }
        let objects = StorageObjectRepo::new(transaction);
        for prepared in &self.objects {
            objects.insert_if_absent(&prepared.object)?;
            objects.bind_version(&self.case_id.0, &self.source.source_id, &prepared.version)?;
        }
        Ok(())
    }
}
