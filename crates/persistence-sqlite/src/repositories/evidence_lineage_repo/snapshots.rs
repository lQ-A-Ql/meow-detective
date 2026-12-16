use domain::evidence_lineage::LineageSnapshot;
use domain::structure::canonical_identity_digest;
use rusqlite::{params, OptionalExtension};

use super::{storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn snapshot(&self, case_id: &str) -> LineageRepoResult<LineageSnapshot> {
        storage::consistent_read(self.conn, || self.current_snapshot(case_id))
    }

    fn current_snapshot(&self, case_id: &str) -> LineageRepoResult<LineageSnapshot> {
        storage::require_case(self.conn, case_id)?;
        let head: Option<(u64, String)> = self.conn.query_row(
            "SELECT sequence,entry_hash FROM forensic_ledger WHERE case_id=?1 ORDER BY sequence DESC LIMIT 1",
            [case_id], |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?;
        let (high_water, hash) = head.unwrap_or((0, domain::LEDGER_GENESIS_HASH.into()));
        self.make_snapshot(case_id, high_water, &hash)
    }

    pub fn validate_snapshot(&self, snapshot: &LineageSnapshot) -> LineageRepoResult<()> {
        storage::consistent_read(self.conn, || self.check_snapshot(snapshot))
    }

    fn check_snapshot(&self, snapshot: &LineageSnapshot) -> LineageRepoResult<()> {
        snapshot.validate()?;
        storage::require_case(self.conn, snapshot.case_id())?;
        let hash = if snapshot.high_water() == 0 {
            domain::LEDGER_GENESIS_HASH.to_string()
        } else {
            self.conn
                .query_row(
                    "SELECT entry_hash FROM forensic_ledger WHERE case_id=?1 AND sequence=?2",
                    params![snapshot.case_id(), storage::number(snapshot.high_water())?],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or(LineageRepoError::InvalidCursor)?
        };
        let expected = self.make_snapshot(snapshot.case_id(), snapshot.high_water(), &hash)?;
        if expected != *snapshot {
            return Err(LineageRepoError::InvalidCursor);
        }
        Ok(())
    }

    fn make_snapshot(
        &self,
        case_id: &str,
        high_water: u64,
        hash: &str,
    ) -> LineageRepoResult<LineageSnapshot> {
        storage::digest(hash)?;
        let manifest = canonical_identity_digest(
            "evidence-lineage-snapshot-v1",
            &(case_id, high_water, hash),
        )?;
        Ok(LineageSnapshot::new(case_id, manifest, high_water)?)
    }
}
