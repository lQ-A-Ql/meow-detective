use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use infrastructure::paging::{decode_opaque_cursor, encode_opaque_cursor};
use persistence_sqlite::repositories::ledger_repo::{
    LedgerBatchVerification, LedgerHead, LedgerRepo, LedgerVerification,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{LedgerPageRequest, LedgerServiceError, LedgerSnapshot};

const DEFAULT_PAGE_LIMIT: u32 = 100;
const MAX_PAGE_LIMIT: u32 = 500;

#[derive(Default)]
pub struct LedgerService {
    snapshot: Mutex<Option<VerifiedSnapshot>>,
}

struct VerifiedSnapshot {
    connection: Connection,
    database: PathBuf,
    case_id: String,
    session_id: String,
    snapshot_id: String,
    data_version: u64,
    head: LedgerHead,
    verification: LedgerVerification,
    batch_verification: LedgerBatchVerification,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    snapshot_id: String,
    case_id: String,
    session_id: String,
    entry_sequence: u64,
    batch_sequence: u64,
    limit: u32,
}

impl LedgerService {
    pub fn clear(&self) -> Result<(), LedgerServiceError> {
        *self
            .snapshot
            .lock()
            .map_err(|_| LedgerServiceError::StatePoisoned)? = None;
        Ok(())
    }

    pub fn snapshot(
        &self,
        database: &Path,
        case_id: &str,
        session_id: &str,
        request: LedgerPageRequest,
    ) -> Result<LedgerSnapshot, LedgerServiceError> {
        let limit = request.limit.unwrap_or(DEFAULT_PAGE_LIMIT);
        if limit == 0 || limit > MAX_PAGE_LIMIT {
            return Err(LedgerServiceError::Invalid(
                "ledger page size must be between 1 and 500".into(),
            ));
        }
        let mut cached = self
            .snapshot
            .lock()
            .map_err(|_| LedgerServiceError::StatePoisoned)?;
        let cursor = request
            .cursor
            .as_ref()
            .map(|value| {
                decode_opaque_cursor::<Cursor>(value)
                    .map_err(|error| LedgerServiceError::Invalid(error.to_string()))
            })
            .transpose()?;
        if cursor.is_none() {
            *cached = None;
            *cached = Some(VerifiedSnapshot::open(database, case_id, session_id)?);
        }
        let snapshot = cached.as_ref().ok_or(LedgerServiceError::SnapshotChanged)?;
        if snapshot.database != database
            || snapshot.case_id != case_id
            || snapshot.session_id != session_id
        {
            *cached = None;
            return Err(LedgerServiceError::SnapshotChanged);
        }
        let cursor = cursor.unwrap_or_else(|| Cursor {
            snapshot_id: snapshot.snapshot_id.clone(),
            case_id: case_id.into(),
            session_id: session_id.into(),
            entry_sequence: 0,
            batch_sequence: 0,
            limit,
        });
        if cursor.snapshot_id != snapshot.snapshot_id
            || cursor.case_id != case_id
            || cursor.session_id != session_id
            || cursor.limit != limit
        {
            return Err(LedgerServiceError::SnapshotChanged);
        }
        match snapshot.page(cursor) {
            Err(LedgerServiceError::SnapshotChanged) => {
                *cached = None;
                Err(LedgerServiceError::SnapshotChanged)
            }
            result => result,
        }
    }
}

impl VerifiedSnapshot {
    fn open(database: &Path, case_id: &str, session_id: &str) -> Result<Self, LedgerServiceError> {
        let connection = persistence_sqlite::open_existing_case_read_only(database)?;
        let data_version = version(&connection)?;
        let transaction = connection
            .unchecked_transaction()
            .map_err(persistence_sqlite::DbError::from)?;
        let repository = LedgerRepo::new(&transaction);
        let head = repository.head(case_id)?;
        let verification = repository.verify(Some(case_id))?;
        let (_, batch_verification) = repository.verified_batches(Some(case_id))?;
        transaction
            .commit()
            .map_err(persistence_sqlite::DbError::from)?;
        if version(&connection)? != data_version {
            return Err(LedgerServiceError::SnapshotChanged);
        }
        let snapshot_id = domain::structure::canonical_identity_digest(
            "verified-ledger-snapshot-v1",
            &(case_id, session_id, &head, uuid::Uuid::new_v4().to_string()),
        )
        .map_err(|error| LedgerServiceError::Invalid(error.to_string()))?;
        Ok(Self {
            connection,
            database: database.into(),
            case_id: case_id.into(),
            session_id: session_id.into(),
            snapshot_id,
            data_version,
            head,
            verification,
            batch_verification,
        })
    }

    fn page(&self, mut cursor: Cursor) -> Result<LedgerSnapshot, LedgerServiceError> {
        if version(&self.connection)? != self.data_version {
            return Err(LedgerServiceError::SnapshotChanged);
        }
        let transaction = self
            .connection
            .unchecked_transaction()
            .map_err(persistence_sqlite::DbError::from)?;
        let repository = LedgerRepo::new(&transaction);
        if repository.head(&self.case_id)? != self.head {
            return Err(LedgerServiceError::SnapshotChanged);
        }
        let page = repository.page_after(
            &self.case_id,
            cursor.entry_sequence,
            cursor.batch_sequence,
            cursor.limit,
        )?;
        transaction
            .commit()
            .map_err(persistence_sqlite::DbError::from)?;
        if version(&self.connection)? != self.data_version {
            return Err(LedgerServiceError::SnapshotChanged);
        }
        cursor.entry_sequence = page
            .entries
            .last()
            .map(|entry| entry.sequence)
            .unwrap_or(cursor.entry_sequence);
        cursor.batch_sequence = page
            .batches
            .last()
            .map(|batch| batch.end_sequence)
            .unwrap_or(cursor.batch_sequence);
        let next_cursor = (page.has_more_entries || page.has_more_batches)
            .then(|| {
                encode_opaque_cursor(&cursor)
                    .map_err(|error| LedgerServiceError::Invalid(error.to_string()))
            })
            .transpose()?;
        Ok(LedgerSnapshot {
            case_id: self.case_id.clone(),
            snapshot_id: self.snapshot_id.clone(),
            head_sequence: self.head.sequence,
            head_hash: self.head.entry_hash.clone(),
            next_cursor,
            entries: page.entries,
            batches: page.batches,
            verification: self.verification.clone(),
            batch_verification: self.batch_verification.clone(),
        })
    }
}

fn version(connection: &Connection) -> Result<u64, LedgerServiceError> {
    connection
        .pragma_query_value(None, "data_version", |row| row.get(0))
        .map_err(persistence_sqlite::DbError::from)
        .map_err(Into::into)
}

#[cfg(test)]
#[path = "../../tests/unit/ledger_service/snapshot.rs"]
mod tests;
