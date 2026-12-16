//! Storage publication fault states for recovery regression tests.

use crate::session::write_conn;
use crate::{CaseWriteAccess, DbResult};

#[derive(Clone, Copy)]
pub enum CatalogFault {
    PendingPhase,
    ExpiredLease,
    PreparedPublication,
    RunningExpiredPhase,
    MissingViewAttempt,
}

pub fn apply_catalog_fault(
    access: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
    fault: CatalogFault,
) -> DbResult<()> {
    let connection = write_conn(access);
    match fault {
        CatalogFault::PendingPhase => {
            connection.execute(
                "UPDATE data_source_processing_phases
                 SET state='pending', owner_id=NULL, attempt_id=NULL, stats_json='{}',
                     last_error=NULL, started_at=NULL, completed_at=NULL,
                     heartbeat_at=NULL, lease_expires_at=NULL, updated_at=datetime('now')
                 WHERE data_source_id=?1 AND phase='catalog'",
                [source_id],
            )?;
        }
        CatalogFault::ExpiredLease => {
            connection.execute(
                "UPDATE data_source_processing_phases SET lease_expires_at='2000-01-01 00:00:00'
                 WHERE data_source_id=?1 AND phase='catalog'",
                [source_id],
            )?;
        }
        CatalogFault::PreparedPublication => {
            connection.execute(
                "UPDATE data_source_catalog_publications SET state='prepared', published_at=NULL
                 WHERE data_source_id=?1",
                [source_id],
            )?;
        }
        CatalogFault::RunningExpiredPhase => {
            connection.execute(
                "UPDATE data_source_processing_phases SET state='running', completed_at=NULL,
                 lease_expires_at='2000-01-01 00:00:00'
                 WHERE data_source_id=?1 AND phase='catalog'",
                [source_id],
            )?;
        }
        CatalogFault::MissingViewAttempt => {
            connection.execute(
                "DELETE FROM structure_view_attempts WHERE derived_source_id=?1",
                [source_id],
            )?;
        }
    }
    Ok(())
}
