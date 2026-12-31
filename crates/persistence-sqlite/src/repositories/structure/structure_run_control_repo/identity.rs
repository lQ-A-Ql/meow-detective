use std::collections::BTreeMap;

use domain::structure::{
    canonical_identity, RunOwner, StructureBootstrapResult, StructureInputRef, StructureSubmission,
};
use rusqlite::{params, OptionalExtension};

use super::{RunControlError, RunControlResult, RunControlScope, StructureRunControlRepo};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// Historical input associations do not renew content access or source revisions.
    pub fn bootstrap_aliases(
        &self,
        owner: &RunOwner,
    ) -> RunControlResult<BTreeMap<String, String>> {
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        let run = self.current(owner)?;
        let submission = self.submission(&run)?;
        let aliases = self.input_aliases(owner, &submission)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(aliases)
    }

    pub(super) fn input_aliases(
        &self,
        owner: &RunOwner,
        submission: &StructureSubmission,
    ) -> RunControlResult<BTreeMap<String, String>> {
        let mut aliases = BTreeMap::new();
        let fingerprint = submission
            .fingerprint()
            .map_err(|_| RunControlError::InvalidRecord)?;
        for input in &submission.inputs {
            let StructureInputRef::Intake { intake } = input else {
                continue;
            };
            let body: Option<String> = self
                .conn
                .query_row(
                    "SELECT result_json FROM structure_run_inputs
                 WHERE case_id=?1 AND run_id=?2 AND ticket_id=?3
                    AND result_kind IN ('frozen','observed')
                 ORDER BY sequence LIMIT 1",
                    params![owner.key.case_id, owner.key.run_id, intake.ticket_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(body) = body else {
                continue;
            };
            let result: StructureBootstrapResult =
                serde_json::from_str(&body).map_err(|_| RunControlError::InvalidRecord)?;
            let capture = result.capture().ok_or(RunControlError::InvalidRecord)?;
            if result.definition().input != *intake
                || result.definition().request_sha256 != fingerprint
                || capture.source.case_id != intake.case_id
                || capture.source.source_id != intake.source_id
                || capture.acquisition_id != intake.acquisition_id
            {
                return Err(RunControlError::InvalidRecord);
            }
            aliases.insert(
                input
                    .identity()
                    .map_err(|_| RunControlError::InvalidRecord)?,
                canonical_identity("source-capture-v1", capture)
                    .map_err(|_| RunControlError::InvalidRecord)?,
            );
        }
        Ok(aliases)
    }
}

pub(super) fn selected(
    scope: &RunControlScope,
    id: &str,
    aliases: &BTreeMap<String, String>,
) -> bool {
    match scope {
        RunControlScope::Run => true,
        RunControlScope::Targets { target_ids } => {
            let canonical = aliases.get(id).map(String::as_str).unwrap_or(id);
            target_ids.iter().any(|candidate| {
                aliases
                    .get(candidate)
                    .map(String::as_str)
                    .unwrap_or(candidate)
                    == canonical
            })
        }
    }
}
