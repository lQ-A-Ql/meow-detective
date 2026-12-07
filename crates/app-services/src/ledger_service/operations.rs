use super::error::LedgerServiceError;
use persistence_sqlite::repositories::ledger_repo::LedgerRepo;
use rusqlite::Connection;

pub fn seal_next_batch(
    conn: &Connection,
    case_id: &str,
) -> Result<Option<persistence_sqlite::repositories::ledger_repo::LedgerBatch>, LedgerServiceError>
{
    Ok(LedgerRepo::new(conn).seal_next_batch(Some(case_id))?)
}

pub fn get_proof(
    conn: &Connection,
    case_id: &str,
    batch_id: &str,
    sequence: u64,
) -> Result<persistence_sqlite::repositories::ledger_repo::LedgerProof, LedgerServiceError> {
    LedgerRepo::new(conn)
        .proof(Some(case_id), batch_id, sequence)?
        .ok_or(LedgerServiceError::NotFound)
}
