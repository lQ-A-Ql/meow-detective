use domain::CaseId;
use persistence_sqlite::repositories::ImportBatchRepo;

use super::{ImportBatchError, Result};

pub fn ready_import_members(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
    batch_id: &str,
) -> Result<Vec<(u32, String)>> {
    let repo = ImportBatchRepo::new(connection);
    let (_, expected) = repo
        .identity(batch_id)?
        .filter(|(case, _)| case == &case_id.0)
        .ok_or(ImportBatchError::InvalidBatch)?;
    let members = repo.ready_member_sources(&case_id.0, batch_id)?;
    if members.iter().map(|(index, _)| *index).ne(0..expected) {
        return Err(ImportBatchError::Incomplete);
    }
    Ok(members)
}
