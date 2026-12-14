use std::path::Path;

use super::error::LedgerServiceError;
use domain::ledger::{LedgerBatch, LedgerProof};
use persistence_sqlite::repositories::ledger_repo::LedgerRepo;
use rusqlite::Connection;

pub fn seal_next_batch(
    conn: &Connection,
    case_id: &str,
) -> Result<Option<LedgerBatch>, LedgerServiceError> {
    Ok(LedgerRepo::new(conn).seal_next_batch(Some(case_id))?)
}

pub fn seal_next_batch_for_db(
    db_path: &Path,
    case_id: &str,
) -> Result<Option<LedgerBatch>, LedgerServiceError> {
    let conn = source_kernel::connection::open_existing_case_db(db_path)?;
    seal_next_batch(&conn, case_id)
}

pub fn get_proof(
    conn: &Connection,
    case_id: &str,
    batch_id: &str,
    sequence: u64,
) -> Result<LedgerProof, LedgerServiceError> {
    LedgerRepo::new(conn)
        .proof(Some(case_id), batch_id, sequence)?
        .ok_or(LedgerServiceError::NotFound)
}

pub fn get_proof_for_db(
    db_path: &Path,
    case_id: &str,
    batch_id: &str,
    sequence: u64,
) -> Result<LedgerProof, LedgerServiceError> {
    let conn = source_kernel::connection::open_existing_case_read_only(db_path)?;
    get_proof(&conn, case_id, batch_id, sequence)
}
