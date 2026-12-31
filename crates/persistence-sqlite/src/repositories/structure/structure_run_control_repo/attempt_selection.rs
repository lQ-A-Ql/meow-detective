use std::collections::BTreeSet;

use domain::structure::{RunOwner, RunState, StructureInputRef, TargetSelector};
use rusqlite::{params, OptionalExtension, TransactionState, MAIN_DB};

use super::{
    RunAttemptSelection, RunControlError, RunControlResult, RunControlScope,
    StructureRunControlRepo,
};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// Record resolved consumer metadata without changing the immutable request or retry intent.
    pub fn record_attempt_selection(
        &self,
        owner: &RunOwner,
        selection: &RunAttemptSelection,
    ) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        let changed = self.record_attempt_selection_in_transaction(owner, selection)?;
        transaction.commit()?;
        Ok(changed)
    }

    pub fn record_attempt_selection_in_transaction(
        &self,
        owner: &RunOwner,
        selection: &RunAttemptSelection,
    ) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.is_autocommit()
            || self.conn.transaction_state(Some(MAIN_DB))? != TransactionState::Write
        {
            return Err(RunControlError::Transaction);
        }
        selection.validate()?;
        let run = self.current(owner)?;
        if !matches!(run.state, RunState::Queued | RunState::Running) {
            return Err(RunControlError::LostOwner);
        }
        let submission = self.submission(&run)?;
        let authorized_inputs = submission
            .inputs
            .iter()
            .map(|input| input.source_id().to_owned())
            .collect::<BTreeSet<_>>();
        if !selection.input_source_ids.is_subset(&authorized_inputs) {
            return Err(RunControlError::UnknownTarget);
        }
        let prior = self.attempt_input_selection(owner)?;
        let mut changed = false;
        match prior.as_ref() {
            Some(prior) if prior.target_ids != selection.target_ids => {
                return Err(RunControlError::Conflict)
            }
            Some(_) => {}
            None => {
                self.validate_resolved_targets(owner, &selection.target_ids)?;
                self.conn.execute(
                    "INSERT INTO structure_run_attempt_selections
                        (case_id,run_id,attempt_id,owner_id,target_ids_json)
                     VALUES (?1,?2,?3,?4,?5)",
                    params![
                        owner.key.case_id,
                        owner.key.run_id,
                        owner.attempt_id,
                        owner.owner_id,
                        serde_json::to_string(&selection.target_ids)
                            .map_err(|_| RunControlError::Limit)?
                    ],
                )?;
                changed = true;
            }
        }
        changed |= self.append_selection_members(owner, selection, prior.as_ref())?;
        Ok(changed)
    }

    pub fn attempt_selection(
        &self,
        owner: &RunOwner,
    ) -> RunControlResult<Option<RunAttemptSelection>> {
        self.read_attempt_selection(owner, true)
    }

    pub fn attempt_input_selection(
        &self,
        owner: &RunOwner,
    ) -> RunControlResult<Option<RunAttemptSelection>> {
        self.read_attempt_selection(owner, false)
    }

    fn read_attempt_selection(
        &self,
        owner: &RunOwner,
        include_work: bool,
    ) -> RunControlResult<Option<RunAttemptSelection>> {
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        self.require_current_owner(owner)?;
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT target_ids_json FROM structure_run_attempt_selections
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id
                ],
                |row| row.get(0),
            )
            .optional()?;
        let selection = json
            .map(|json| -> RunControlResult<RunAttemptSelection> {
                let mut selection = RunAttemptSelection {
                    target_ids: serde_json::from_str(&json)
                        .map_err(|_| RunControlError::InvalidRecord)?,
                    ..Default::default()
                };
                self.read_selection_members(owner, &mut selection, include_work)?;
                selection.validate()?;
                Ok(selection)
            })
            .transpose()?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(selection)
    }

    pub fn required_input_source_ids(
        &self,
        owner: &RunOwner,
    ) -> RunControlResult<BTreeSet<String>> {
        if let Some(selection) = self.attempt_input_selection(owner)? {
            return Ok(selection.input_source_ids);
        }
        if self.retry_intent(owner)?.is_some() {
            return Err(RunControlError::SelectionRequired);
        }
        let run = self.current(owner)?;
        let inputs: Vec<StructureInputRef> = run
            .registration
            .request
            .payload
            .get("inputs")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| RunControlError::InvalidRecord)?
            .unwrap_or_default();
        Ok(inputs
            .into_iter()
            .map(|input| input.source_id().to_owned())
            .collect())
    }

    pub fn selected_target_ids(&self, owner: &RunOwner) -> RunControlResult<BTreeSet<String>> {
        let run = self.current(owner)?;
        let targets: Vec<TargetSelector> = run
            .registration
            .request
            .payload
            .get("targets")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| RunControlError::InvalidRecord)?
            .unwrap_or_default();
        if targets.len() > 4096 {
            return Err(RunControlError::Limit);
        }
        let requested = targets
            .into_iter()
            .map(|target| {
                target
                    .identity()
                    .map_err(|_| RunControlError::InvalidRecord)
            })
            .collect::<RunControlResult<BTreeSet<_>>>()?;
        if let Some(selection) = self.attempt_input_selection(owner)? {
            return Ok(requested
                .intersection(&selection.target_ids)
                .cloned()
                .collect());
        }
        match self.retry_intent(owner)?.map(|intent| intent.scope) {
            None => Ok(requested),
            Some(RunControlScope::Targets { target_ids }) => {
                Ok(requested.intersection(&target_ids).cloned().collect())
            }
            Some(RunControlScope::Run) => Err(RunControlError::SelectionRequired),
        }
    }

    fn validate_resolved_targets(
        &self,
        owner: &RunOwner,
        target_ids: &BTreeSet<String>,
    ) -> RunControlResult<()> {
        let Some(intent) = self.retry_intent(owner)? else {
            return Ok(());
        };
        if let RunControlScope::Targets {
            target_ids: requested,
        } = intent.scope
        {
            let aliases = self.bootstrap_aliases(owner)?;
            let expected = requested
                .iter()
                .map(|id| aliases.get(id).unwrap_or(id).clone())
                .collect::<BTreeSet<_>>();
            let actual = target_ids
                .iter()
                .map(|id| aliases.get(id).unwrap_or(id).clone())
                .collect::<BTreeSet<_>>();
            if expected != actual {
                return Err(RunControlError::Conflict);
            }
        }
        Ok(())
    }
}
