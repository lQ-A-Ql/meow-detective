use domain::evidence_lineage::AssertionIdentity;
use domain::structure::canonical_identity;
use rusqlite::{params, Transaction};

use super::{storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ProjectionRequest};

impl EvidenceLineageRepo<'_> {
    pub(super) fn create_projection_intents(
        &self,
        identity: &AssertionIdentity,
        manifest_sha256: &str,
        sequence: u64,
        projections: &[ProjectionRequest],
    ) -> LineageRepoResult<Vec<String>> {
        let mut identities = std::collections::BTreeSet::new();
        for request in projections {
            request.validate()?;
            let id = canonical_identity(
                "lineage-projection-intent-v1",
                &(identity, &request.projection, manifest_sha256),
            )?;
            if !identities.insert(id.clone()) {
                return Err(LineageRepoError::Invalid("duplicate projection requests"));
            }
            if let Some(prior) = self.projection_intent(identity.case_id(), &id)? {
                if prior.assertion_version_id != identity.version_id()
                    || prior.projection != request.projection
                    || prior.manifest_sha256 != manifest_sha256
                    || prior.ledger_sequence != sequence
                {
                    return Err(LineageRepoError::Conflict("projection intent"));
                }
                continue;
            }
            self.conn.execute(
                "INSERT INTO lineage_projection_intents(
                    case_id,intent_id,assertion_version_id,projection,manifest_sha256,ledger_sequence
                 ) VALUES(?1,?2,?3,?4,?5,?6)",
                params![identity.case_id(),id,identity.version_id(),request.projection,manifest_sha256,sequence],
            )?;
        }
        Ok(identities.into_iter().collect())
    }

    /// A caller-supplied clock allows the recovery scheduler to use one timestamp per batch.
    pub fn recover_expired_projections_in_transaction(
        &self,
        tx: &Transaction<'_>,
        case_id: &str,
        now_ms: u64,
        limit: u16,
    ) -> LineageRepoResult<Vec<String>> {
        self.require_transaction(tx)?;
        storage::require_case(self.conn, case_id)?;
        storage::number(now_ms)?;
        if !(1..=super::MAX_LINEAGE_PAGE_ROWS).contains(&limit) {
            return Err(LineageRepoError::Limit("projection recovery batch"));
        }
        storage::atomic(tx, || {
            let mut statement = self.conn.prepare(
                "SELECT intent_id FROM lineage_projection_intents
                 WHERE case_id=?1 AND state='running' AND lease_until_ms<=?2
                 ORDER BY lease_until_ms,intent_id LIMIT ?3",
            )?;
            let ids = statement
                .query_map(params![case_id, now_ms, limit], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            for id in &ids {
                let changed = self.conn.execute(
                    "UPDATE lineage_projection_intents SET state='pending',owner_id=NULL,
                        lease_until_ms=NULL,failure_code=NULL
                     WHERE case_id=?1 AND intent_id=?2 AND state='running' AND lease_until_ms<=?3",
                    params![case_id, id, now_ms],
                )?;
                if changed != 1 {
                    return Err(LineageRepoError::LostProjectionOwner);
                }
            }
            Ok(ids)
        })
    }
}
