use std::collections::BTreeSet;

use domain::structure::RunOwner;
use rusqlite::params;

use super::{RunAttemptSelection, RunControlError, RunControlResult, StructureRunControlRepo};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    pub fn record_work_members_in_transaction(
        &self,
        owner: &RunOwner,
        work_keys: &BTreeSet<String>,
    ) -> RunControlResult<()>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.transaction_state(Some(rusqlite::MAIN_DB))?
            != rusqlite::TransactionState::Write
        {
            return Err(RunControlError::Transaction);
        }
        self.require_current_owner(owner)?;
        let selected: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_run_attempt_selections
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?;
        if !selected {
            return Ok(());
        }
        for key in work_keys {
            super::model::label(key)?;
            self.conn.execute(
                "INSERT INTO structure_run_selection_members
                    (case_id,run_id,attempt_id,member_kind,member_id)
                 SELECT ?1,?2,?3,'work',?4 WHERE EXISTS(
                    SELECT 1 FROM structure_run_activity_links
                    WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4
                 ) AND NOT EXISTS(
                    SELECT 1 FROM structure_run_selection_members
                    WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                        AND member_kind='work' AND member_id=?4
                 )",
                params![owner.key.case_id, owner.key.run_id, owner.attempt_id, key],
            )?;
        }
        Ok(())
    }

    pub(super) fn append_selection_members(
        &self,
        owner: &RunOwner,
        selection: &RunAttemptSelection,
        prior: Option<&RunAttemptSelection>,
    ) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let mut union = selection.clone();
        if let Some(prior) = prior {
            union
                .input_source_ids
                .extend(prior.input_source_ids.iter().cloned());
        }
        union.validate()?;
        let mut changed = false;
        for (kind, ids) in [
            ("work", &selection.work_keys),
            ("input", &selection.input_source_ids),
        ] {
            for id in ids {
                changed |= self.conn.execute(
                    "INSERT INTO structure_run_selection_members
                        (case_id,run_id,attempt_id,member_kind,member_id)
                     SELECT ?1,?2,?3,?4,?5 WHERE NOT EXISTS (
                        SELECT 1 FROM structure_run_selection_members
                        WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                            AND member_kind=?4 AND member_id=?5
                     )",
                    params![
                        owner.key.case_id,
                        owner.key.run_id,
                        owner.attempt_id,
                        kind,
                        id
                    ],
                )? == 1;
            }
        }
        Ok(changed)
    }

    pub(super) fn read_selection_members(
        &self,
        owner: &RunOwner,
        selection: &mut RunAttemptSelection,
        include_work: bool,
    ) -> RunControlResult<()> {
        let mut statement = self.conn.prepare(
            "SELECT member_kind,member_id FROM structure_run_selection_members
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                AND (?4 OR member_kind='input') ORDER BY member_kind,member_id
             LIMIT 5121",
        )?;
        let rows = statement.query_map(
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                include_work
            ],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;
        for row in rows {
            let (kind, id) = row?;
            match kind.as_str() {
                "work" => {
                    selection.work_keys.insert(id);
                }
                "input" => {
                    selection.input_source_ids.insert(id);
                }
                _ => return Err(RunControlError::InvalidRecord),
            }
        }
        Ok(())
    }
}
