use domain::structure::{BootstrapActivityDefinition, RunKey, RunOwner, StructureBootstrapResult};
use rusqlite::{params, OptionalExtension, Row};

use crate::repositories::structure_run_repo::StructureRunRepo;

use super::{
    record, RunInputRecord, RunInputStatistics, StructureRunInputError, StructureRunInputRepo,
    StructureRunInputResult, MAX_RUN_INPUT_BYTES,
};

pub(super) const INPUT_COLUMNS: &str =
    "SELECT sequence,case_id,run_id,attempt_id,owner_id,intake_owner_id,ticket_id,
                        work_key,input_subject_id,definition_blake3,result_blake3,definition_json,
        activity_event_sequence,result_kind,result_json FROM structure_run_inputs";

impl<M: crate::CaseAccessMode> StructureRunInputRepo<'_, M> {
    /// Historical metadata only; this lookup does not renew a live evidence scope.
    pub fn find(
        &self,
        owner: &RunOwner,
        ticket_id: &str,
    ) -> StructureRunInputResult<Option<RunInputRecord>> {
        owner.validate()?;
        record::label(ticket_id, 1024)?;
        let raw = self
            .connection
            .query_row(
                &format!(
                    "{INPUT_COLUMNS} WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                AND owner_id=?4 AND ticket_id=?5"
                ),
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    ticket_id
                ],
                raw_record,
            )
            .optional()?;
        raw.map(decode_record).transpose()
    }

    pub fn find_by_work(
        &self,
        owner: &RunOwner,
        work_key: &str,
    ) -> StructureRunInputResult<Option<RunInputRecord>> {
        owner.validate()?;
        record::label(work_key, 512)?;
        let raw = self
            .connection
            .query_row(
                &format!(
                    "{INPUT_COLUMNS} WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                AND owner_id=?4 AND work_key=?5"
                ),
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    work_key
                ],
                raw_record,
            )
            .optional()?;
        raw.map(decode_record).transpose()
    }

    pub fn current_attempt_statistics(
        &self,
        owner: &RunOwner,
    ) -> StructureRunInputResult<RunInputStatistics> {
        owner.validate()?;
        let transaction = self
            .connection
            .is_autocommit()
            .then(|| self.connection.unchecked_transaction())
            .transpose()?;
        let run = StructureRunRepo::<M>::from_conn(self.connection)
            .get(&owner.key)?
            .ok_or(StructureRunInputError::LostOwner)?;
        if run.registration.owner != *owner {
            return Err(StructureRunInputError::LostOwner);
        }
        let required =
            crate::repositories::structure_run_control_repo::StructureRunControlRepo::<M>::from_conn(
                self.connection,
            )
            .required_input_source_ids(owner)
            .map_err(|error| StructureRunInputError::RunStorage(error.into_run_error()))?;
        let inputs_json = serde_json::to_string(&required)?;
        let registered: u64 = self.connection.query_row(
            "SELECT COUNT(*) FROM structure_run_activity_links AS link
             JOIN structure_run_activity_definitions AS definition
                ON definition.case_id=link.case_id AND definition.run_id=link.run_id
                    AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND json_extract(definition.definition_json,'$.kind')='source_bootstrap'
                AND json_extract(definition.definition_json,'$.bootstrap.input.sourceId')
                    IN (SELECT value FROM json_each(?4))",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                inputs_json
            ],
            |row| row.get(0),
        )?;
        let (frozen, observed, failed, cancelled): (u64, u64, u64, u64) = self.connection.query_row(
            "SELECT COALESCE(SUM(result_kind='frozen'),0),
                    COALESCE(SUM(result_kind='observed'),0),
                    COALESCE(SUM(result_kind='failed'),0),
                    COALESCE(SUM(result_kind='failed'
                        AND json_extract(result_json,'$.failure.kind')='cancelled'),0)
             FROM structure_run_inputs WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                AND json_extract(definition_json,'$.bootstrap.input.sourceId')
                    IN (SELECT value FROM json_each(?5))",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id, owner.owner_id, inputs_json],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        let unrecorded = registered
            .checked_sub(frozen + observed + failed)
            .ok_or(StructureRunInputError::InvalidRecord)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(RunInputStatistics {
            owner: owner.clone(),
            registered,
            frozen,
            observed,
            failed,
            cancelled,
            unrecorded,
        })
    }
}

pub(super) struct RawInputRecord {
    sequence: u64,
    owner: RunOwner,
    intake_owner_id: String,
    ticket_id: String,
    work_key: String,
    input_subject_id: String,
    definition_digest: String,
    result_digest: String,
    definition_json: String,
    activity_event_sequence: u64,
    result_kind: String,
    result_json: String,
}

impl RawInputRecord {
    pub(super) fn bytes(&self) -> usize {
        self.definition_json.len() + self.result_json.len()
    }
}

pub(super) fn raw_record(row: &Row<'_>) -> rusqlite::Result<RawInputRecord> {
    Ok(RawInputRecord {
        sequence: row.get(0)?,
        owner: RunOwner {
            key: RunKey {
                case_id: row.get(1)?,
                run_id: row.get(2)?,
            },
            attempt_id: row.get(3)?,
            owner_id: row.get(4)?,
        },
        intake_owner_id: row.get(5)?,
        ticket_id: row.get(6)?,
        work_key: row.get(7)?,
        input_subject_id: row.get(8)?,
        definition_digest: row.get(9)?,
        result_digest: row.get(10)?,
        definition_json: row.get(11)?,
        activity_event_sequence: row.get(12)?,
        result_kind: row.get(13)?,
        result_json: row.get(14)?,
    })
}

pub(super) fn decode_record(raw: RawInputRecord) -> StructureRunInputResult<RunInputRecord> {
    if raw.bytes() > MAX_RUN_INPUT_BYTES {
        return Err(StructureRunInputError::Limit);
    }
    raw.owner.validate()?;
    record::label(&raw.intake_owner_id, 1024)?;
    let definition: BootstrapActivityDefinition = serde_json::from_str(&raw.definition_json)?;
    let result: StructureBootstrapResult = serde_json::from_str(&raw.result_json)?;
    let kind = match &result {
        StructureBootstrapResult::Frozen { receipt } => {
            if receipt.owner_id != raw.intake_owner_id {
                return Err(StructureRunInputError::InvalidRecord);
            }
            "frozen"
        }
        StructureBootstrapResult::Observed { receipt } => {
            if receipt.owner_id != raw.intake_owner_id {
                return Err(StructureRunInputError::InvalidRecord);
            }
            "observed"
        }
        StructureBootstrapResult::Failed { .. } => "failed",
    };
    if raw.sequence == 0
        || raw.activity_event_sequence == 0
        || raw.owner.key.case_id != definition.bootstrap.input.case_id
        || result.definition() != &definition.bootstrap
        || raw.ticket_id != definition.bootstrap.input.ticket_id
        || raw.work_key != definition.key()?
        || raw.input_subject_id != definition.input_subject_id
        || raw.definition_digest != definition.definition_digest()?
        || raw.result_digest != record::result_digest(&result)?
        || raw.result_kind != kind
    {
        return Err(StructureRunInputError::InvalidRecord);
    }
    Ok(RunInputRecord {
        sequence: raw.sequence,
        owner: raw.owner,
        work_key: raw.work_key,
        ticket_id: raw.ticket_id,
        intake_owner_id: raw.intake_owner_id,
        activity_event_sequence: raw.activity_event_sequence,
        definition,
        result,
    })
}
