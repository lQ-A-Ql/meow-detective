use domain::structure::RunOwner;
use rusqlite::params;

use super::{RunAttemptSelection, RunControlError, RunControlResult, StructureRunControlRepo};

impl StructureRunControlRepo<'_> {
    pub(super) fn append_selection_members(
        &self,
        owner: &RunOwner,
        selection: &RunAttemptSelection,
        prior: Option<&RunAttemptSelection>,
    ) -> RunControlResult<bool> {
        let mut union = selection.clone();
        if let Some(prior) = prior {
            union.work_keys.extend(prior.work_keys.iter().cloned());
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
    ) -> RunControlResult<()> {
        let mut statement = self.conn.prepare(
            "SELECT member_kind,member_id FROM structure_run_selection_members
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 ORDER BY member_kind,member_id
             LIMIT 5121",
        )?;
        let rows = statement.query_map(
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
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
