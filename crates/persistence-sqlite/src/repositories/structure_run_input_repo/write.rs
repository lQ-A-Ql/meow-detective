use domain::structure::{BootstrapActivityDefinition, RunOwner, StructureBootstrapResult};
use rusqlite::{params, TransactionState, MAIN_DB};

use super::{
    record, RunInputSourceReceipt, StructureRunInputError, StructureRunInputRepo,
    StructureRunInputResult, MAX_RUN_INPUT_BYTES,
};

impl<M: crate::CaseAccessMode> StructureRunInputRepo<'_, M> {
    /// Call after StructureRunRepo's terminal activity transition in the same BEGIN IMMEDIATE.
    /// The caller owns the input fence and must abort its transaction on any error.
    pub fn insert_in_transaction(
        &self,
        owner: &RunOwner,
        definition: &BootstrapActivityDefinition,
        result: &StructureBootstrapResult,
        original_receipt: Option<&RunInputSourceReceipt>,
    ) -> StructureRunInputResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        if self.connection.is_autocommit()
            || self.connection.transaction_state(Some(MAIN_DB))? != TransactionState::Write
        {
            return Err(StructureRunInputError::WriteTransactionRequired);
        }
        record::validate_binding(owner, definition, result)?;
        let work_key = definition.key()?;
        let ticket_id = &definition.bootstrap.input.ticket_id;
        if let Some(existing) = self.find(owner, ticket_id)? {
            if existing.definition != *definition || existing.result != *result {
                return Err(StructureRunInputError::Conflict);
            }
            return Ok(false);
        }
        if self.find_by_work(owner, &work_key)?.is_some() {
            return Err(StructureRunInputError::Conflict);
        }
        let definition_json = serde_json::to_string(definition)?;
        let result_json = serde_json::to_string(result)?;
        if definition_json.len() + result_json.len() > MAX_RUN_INPUT_BYTES {
            return Err(StructureRunInputError::Limit);
        }
        let (producer, activity_event_sequence) =
            self.require_authorization(owner, definition, result, original_receipt)?;
        let result_kind = match result {
            StructureBootstrapResult::Frozen { .. } => "frozen",
            StructureBootstrapResult::Observed { .. } => "observed",
            StructureBootstrapResult::Failed { .. } => "failed",
        };
        self.connection.execute(
            "INSERT INTO structure_run_inputs (
                case_id,run_id,attempt_id,owner_id,intake_owner_id,ticket_id,work_key,
                input_subject_id,definition_sha256,result_sha256,definition_json,
                activity_event_sequence,result_kind,result_json
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                producer,
                ticket_id,
                work_key,
                definition.input_subject_id,
                definition.definition_digest()?,
                record::result_digest(result)?,
                definition_json,
                activity_event_sequence,
                result_kind,
                result_json,
            ],
        )?;
        Ok(true)
    }
}
