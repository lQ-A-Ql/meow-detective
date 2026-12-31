use domain::structure::{AcquisitionId, StructureIntakeRef};
use rusqlite::{params, OptionalExtension};

use super::{
    StructureIntakeError, StructureIntakeRecord, StructureIntakeRepo, StructureIntakeState,
};

impl<M: crate::CaseAccessMode> StructureIntakeRepo<'_, M> {
    pub fn insert_pending(
        &self,
        record: &StructureIntakeRecord,
    ) -> Result<bool, StructureIntakeError>
    where
        M: crate::CaseWriteMode,
    {
        record.validate()?;
        if record.state != StructureIntakeState::Pending || record.owner_id.is_some() {
            return Err(StructureIntakeError::InvalidAuthorization);
        }
        let transaction = self
            .connection
            .is_autocommit()
            .then(|| {
                rusqlite::Transaction::new_unchecked(
                    self.connection,
                    rusqlite::TransactionBehavior::Immediate,
                )
            })
            .transpose()
            .map_err(crate::DbError::from)?;
        let inserted = self
            .connection
            .execute(
                "INSERT INTO structure_intakes (
                    case_id, ticket_id, source_id, acquisition_id, request_sha256, locator_json, state
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending')
                 ON CONFLICT(case_id, ticket_id) DO NOTHING",
                params![
                    record.input.case_id,
                    record.input.ticket_id,
                    record.input.source_id,
                    record.input.acquisition_id.0,
                    record.request_sha256,
                    record.locator_json,
                ],
            )
            .map_err(crate::DbError::from)?
            == 1;
        if !inserted {
            let stored = self
                .find(&record.input.case_id, &record.input.ticket_id)?
                .ok_or(StructureIntakeError::NotFound)?;
            if stored.input != record.input
                || stored.request_sha256 != record.request_sha256
                || stored.locator_json != record.locator_json
            {
                return Err(StructureIntakeError::ConflictingAuthorization);
            }
        }
        if let Some(transaction) = transaction {
            transaction.commit().map_err(crate::DbError::from)?;
        }
        Ok(inserted)
    }

    pub fn find(
        &self,
        case_id: &str,
        ticket_id: &str,
    ) -> Result<Option<StructureIntakeRecord>, StructureIntakeError> {
        let row = self
            .connection
            .query_row(
                "SELECT source_id, acquisition_id, request_sha256, locator_json,
                        state, owner_id, capture_json, failure_json
                 FROM structure_intakes WHERE case_id=?1 AND ticket_id=?2",
                params![case_id, ticket_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                    ))
                },
            )
            .optional()
            .map_err(crate::DbError::from)?;
        row.map(
            |(
                source_id,
                acquisition,
                request_sha256,
                locator_json,
                state,
                owner,
                capture,
                failure,
            )| {
                let record = StructureIntakeRecord {
                    input: StructureIntakeRef {
                        case_id: case_id.into(),
                        ticket_id: ticket_id.into(),
                        source_id,
                        acquisition_id: AcquisitionId::new(acquisition)
                            .map_err(|_| StructureIntakeError::InvalidAuthorization)?,
                    },
                    request_sha256,
                    locator_json,
                    state: match state.as_str() {
                        "pending" => StructureIntakeState::Pending,
                        "frozen" => StructureIntakeState::Frozen,
                        "observed" => StructureIntakeState::Observed,
                        "failed" => StructureIntakeState::Failed,
                        _ => return Err(StructureIntakeError::InvalidAuthorization),
                    },
                    owner_id: owner,
                    capture: capture.as_deref().map(serde_json::from_str).transpose()?,
                    failure: failure.as_deref().map(serde_json::from_str).transpose()?,
                };
                record.validate()?;
                Ok(record)
            },
        )
        .transpose()
    }
}
