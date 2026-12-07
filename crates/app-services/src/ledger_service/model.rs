#[derive(Debug, Default)]
pub struct LedgerPageRequest {
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}

pub struct LedgerSnapshot {
    pub case_id: String,
    pub snapshot_id: String,
    pub head_sequence: u64,
    pub head_hash: Option<String>,
    pub next_cursor: Option<String>,
    pub entries: Vec<persistence_sqlite::repositories::ledger_repo::LedgerEntry>,
    pub batches: Vec<persistence_sqlite::repositories::ledger_repo::LedgerBatch>,
    pub verification: persistence_sqlite::repositories::ledger_repo::LedgerVerification,
    pub batch_verification: persistence_sqlite::repositories::ledger_repo::LedgerBatchVerification,
}
