use domain::CaseId;
use persistence_sqlite::repositories::LinuxImportSetRepo;

use super::{ClusterServiceError, Result};

pub(super) fn ready_import_members(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &CaseId,
    import_set_id: &str,
) -> Result<Vec<(u32, String)>> {
    let repo = LinuxImportSetRepo::new(connection);
    let (_, expected) = repo
        .identity(import_set_id)?
        .filter(|(case, _)| case == &case_id.0)
        .ok_or(ClusterServiceError::InvalidClusterId)?;
    let members = repo.ready_member_sources(&case_id.0, import_set_id)?;
    if members.iter().map(|(index, _)| *index).ne(0..expected) {
        return Err(ClusterServiceError::IncompleteImportSet);
    }
    Ok(members)
}
